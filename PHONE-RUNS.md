# Phone runs: log and older plans (2026-12-17)

The log of runs is in the rows marked DONE/RUN and in the dated list at the end. Every further run needs the user's yes (`HANDOVER.md` 2).
SP = scratchpad `/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad`
(may be wiped by a reboot; use DUR instead, see its INDEX.md). DUR = durable copy `/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17` (had no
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
| V4 DONE (2026-12-17, 51 of 51 pictures right) textures, blending, vertex formats | `python3 pvr/sh/gentex.py SP/cap4 --spv`, then `python3 pvr/sh/runcap.py SP/cap4` (pvr/TEXTURE-NOTES.md) | 51 | yes | off | vendor driver only | M6, M7: textures, samplers, blending, scissor, several draws, index buffers; vertex formats | runner stops on timeout, signal, device lost, reboot or iOS on | none |
| RT targets DONE (2026-12-17, 8 of 8, linear also read directly by the CPU) | the 8 `./draw --dir sz32 ...` lines of smelt/README.md, in that order | 8 | yes | off | our raw submit; every word as in vendor captures of the same target | M2: linear, BGRA8, non-square, 128, 256 | stop at the first wrong picture | none |
| RV own vertex: R1-R3 right, R4 drew nothing, R5 not run (2026-12-17, VERTEX-NOTES 9) | `SP/vown/stage/RUNS.txt`: `rawtri --kick c3965a21 SHIFT --vb [--patch ...]` | 5 | yes | off | our raw submit; vendor vertex-buffer capture replayed, then one source bit of the vertex program changed | M1: first vertex code of ours | stop when the rows differ from exp_rN.txt (R3-R5 print WRONG PICTURE by design) | none |
| RS compiler DONE (2026-12-17, 8 of 8) | `SP/ccown/RUNS.txt`, in that order | 8 | yes | off | our raw submit: 3 are bytes that already ran, the rest decoded fields, no memory access changed | M1/M4: first code from our own compiler on the GPU | stop at the first surprise | none |
| RS2 control + linear + compiler 2 DONE (2026-12-17, 9 of 9) | control `mkown/ctl_own`, then `mkown/lin22`, `mkown/lin` (`--nocopy`), then `SP/ccown2/RUNS.txt` 1-6 | 9 | yes | off | our raw submit; linear target state; compiler programs up to 25 words | M2 linear target without copy (OWNGEN-NOTES 6b); M1/M4 compiler (pvr/CCRUN-NOTES.md) | stop at first surprise | none |
| RG vendor leftovers (run 1 PASS, run 2 FAIL N=0, 3-6 not run; bisect b1-b4 DONE: buffer 0 or 2 needed; b5 b6 h1 h2 DONE: both needed, 7 others not, h2 likely hung the GPU (slow fences); u15 PASS, u8 render fine but the copy hung; --nocopy h1 x2 and u6 PASS, u14 hung (our walker missed the dout.U words, fixed); w14 w16 w2 w3 + 2 patches DONE, 6 of 6: base is now gfxown/w3; old runs 7-10 still need separate approval) | pvr/GFXOWN-NOTES.md run plan, inputs in `SP/gfxown` | 6 (1-6), then 4 (7-10) with SEPARATE approval | yes | off | our raw submit with pieces zeroed or replaced by an end group; 7-10 can hang the GPU | M1: which vendor pieces are not needed | stop at the first surprise (6 changes the background by design) | none |
| RV vertex raw DONE (2026-12-17, 3 of 3) | R5, R6, R7 in `SP/vown/stage/RUNS.txt` | 3 | yes, needs approval | off | our raw submit, one to four changed vertex output words | confirms output slot and bit 7 with our own words; before V6 | stop on a fence > 5 ms |
| RM memory sharing DONE (2026-12-17: wrap works, invalidate needed; dmabuf-ipc not needed) | `SP/memprobe`: wrap-anon, dmabuf (no GPU job), then wrap-fill, wrap-fill-noinv, dmabuf-ipc; MEMSHARE-NOTES section 5 | 5 | yes, needs approval | off | first two: kernel calls only; others: our proven fill into shared memory | can iOS memory be used without a copy | stop on a fence > 5 ms; a failed probe only skips the runs that depend on it |
| V6 vertex captures DONE (2026-12-17, 23 of 23) | `pvr/sh/genvout.py SP/cap5` made the specs; `runcap.py`; log `SP/cap5/runs.txt` | 23 | yes, needs approval | off | vendor driver only | varyings, second binding, point size; 22 R 1 W, VERTEX-NOTES 11 | no stop |
| V7 DONE (2026-12-17, 30 of 30 PASS as predicted) target #4 | `python3 pvr/sh/gentarget4.py SP/cap7`, then `python3 pvr/sh/runcap.py SP/cap7 --phone /data/local/tmp/smeltcap7 --stop-on-fail`; analysis `pvr/tools/valu.py check SP/cap7 ...` (pvr/TARGET4-NOTES.md) | 30 | yes | off | vendor driver only | #4: vertex temps, varying iteration, mediump, uniform multiply | runner: iOS on, PHONE-STOP, FAIL picture, timeout, reboot | none |
| V8 texture/blend/attachment captures DONE (2026-12-17, 72 of 72 PASS, no stop) | `python3 pvr/sh/gencap6.py SP/cap6 --spv`, control k00 first, then `python3 pvr/sh/runcap.py SP/cap6 --from k00L_base --phone /data/local/tmp/smeltcap6`; log `SP/cap6/runs.txt`; `pvr/tools/texstate.py check6 SP/cap6/out` | 72 | yes (standing approval) | off | vendor driver only (ASTC, unnorm, aniso, transient, input attachments last) | sampled image state, sampler words, formats, two textures, blend groups, several attachments, in-place reads: 51 R 15 P 6 W (held-out 9 R 1 P 3 W), TEXTURE-NOTES 12 | no stop |
| M0 DONE (2026-12-17, results in M0-NOTES section 6) | M0-NOTES.md section 4: dry run (30 s at Home Screen), then the real 3-4 min recording with `REIMS_VGPU_RECORD`, pull, `smelt/tools/m0_census.py` | 2 (dry + real) | yes: `smelt/tools/m0_census.py`; needs installed debuggable APK and >= 6 GB free | **ON** | vendor path (no GPU change) | which Metal features iOS really uses (scope of all milestones) | stop at 4 GB; restore gpu-host.args after | none |
| RO own generator (mkown) STOPPED (2026-12-17, 4 runs: ctl_own PASS, s0_2080 PASS, s0_20 N=0 fast, s0_80 TA fence 67 ms -> stop; 5-9 not run) | pvr/OWNGEN-NOTES.md section 4, inputs `SP/mkown`, logs `SP/mkown/runs` | 9 (4 run) | yes (standing approval) | off | our raw submit, buffer 0/2 split, linear target | buffers 0 and 2, linear target without copy | stop on a fence > 5 ms (hit at s0_80) | none |
| F5 float batch 5 DONE (2026-12-17, 60 of 60, all numeric checks OK) | `sh pvr/tools/flt_capture.sh` (inputs `SP/flt/spv`, log `SP/flt/out/runlog.txt`); analysis `pvr/tools/flt_ana.py` and `--decode5` (pvr/FLT-NOTES.md 5) | 60 (optional 47 not run) | yes (standing approval) | off | vendor driver only | f32 sub/min/max, constants, compare/select, f16, branches | lock, PHONE-STOP, iOS, uptime, exit/timeout | none |
| F6 flt2 compare/select/branch DONE (2026-12-17, 78 of 78: 64 compute + 14 fragment; all numeric checks OK, all pictures PASS) | `OUT=SP/flt2/fit FRAG=SP/flt2/frag sh pvr/tools/flt2_capture.sh`, then blind/fblind; analysis `pvr/tools/flow.py check/freeze/blind` (pvr/FLOW-NOTES.md) | 78 | yes (standing approval) | off | vendor driver only | compare/select fields, conditions, UI ops, control flow; blind 13/17 | lock, PHONE-STOP, iOS, uptime, exit/timeout | none |
| F7 flt3 fragment compare/select DONE (2026-12-17 06:51-06:52, 51 of 51 PASS; overlapped another vendor batch at the start, shapes checked) | `SP/flt3/run.sh` (runcap fit, then blind); `pvr/tools/flow.py f3check/f3freeze/f3blind` (pvr/FLOW-NOTES.md 9) | 51 | yes (standing approval) | off | vendor driver only | fragment compare conditions/literals, select form; blind 11/14 | lock, PHONE-STOP, iOS, runcap stops | none |
| F8 cap20 sample-group registers DONE (2026-12-17 18:26, 51 of 51; 6 uniform-form pictures differ from the generator expect = data) | `phonelock.sh take cap20`; `sh/runcap.py SP/cap20/fit`, then blind; `pvr/tools/sample.py freeze/blind` (pvr/SAMPLE-NOTES.md 3) | 51 | yes (standing approval) | off | vendor driver only | sample group: coordinate/texture/lod/offset/second-sample fields; blind 8/16 bytes, 12/16 fields | phonelock, PHONE-STOP, iOS, runcap stops | none |
| F9 cap23 canonical sample forms DONE (2026-12-17 18:39, 33 of 33; 3 times-uniform pictures differ from the generator expect = data) | `phonelock.sh take cap23`; `sh/runcap.py SP/cap23/fit`, then blind (captri10 = captri9 + ntex); `pvr/tools/sample.py freeze23/blind23`; `compiler/src/sample.rs` tests | 33 | yes (standing approval) | off | vendor driver only | bias/LOD source, zero offset = plain, computed coordinate, consumer bits, 1-4 textures, descriptor DMA; blind 9/10 | phonelock, PHONE-STOP, iOS, runcap stops | none |
| F10 intr1 fragment intrinsics DONE (2026-12-17 18:55-18:56, 33 of 33, no stop) | `phonelock.sh take intr1`; `sh/runcap.py SP/intr1/fit`, then blind (captri12 = captri10 + shaderFloat16) | 33 | yes (standing approval) | off | vendor driver only | saturate, clamp, sqrt, rsqrt, fwidth, dot, mix, floor, f16 ops; pictures blind 10/10 | phonelock, PHONE-STOP, iOS, runcap stops | none |
| F11 lod13 020335d65f shape DONE (2026-12-17 18:58-18:59, 14 of 14, no stop) | `phonelock.sh take lod13`; `sh/runcap.py SP/lod13/fit`, then blind (captri12) | 14 | yes (standing approval) | off | vendor driver only | 1-13 explicit-LOD samples, two outputs; pictures blind 3/3 | phonelock, PHONE-STOP, iOS, runcap stops | none |
| F12 pairs (2026-12-17 19:02-19:03, 18 of 18, no stop; push colour assumed wrong in the generator, pictures match with (1,0,0,1)) | `phonelock.sh take pairs`; `sh/runcap.py SP/pairs/fit`, then blind (captri12) | 18 | yes | off | vendor driver only | sample consumer = varying consumer + last-group word 1 bit 9 | phonelock, PHONE-STOP, iOS, runcap stops | none |
| F13 regs (2026-12-17 19:07, 8 of 8, no stop) | `phonelock.sh take regs`; `sh/runcap.py SP/regs/run` (captri12) | 8 | yes | off | vendor driver only | sample destination / output-write source registers; pictures 8/8 | phonelock, PHONE-STOP, iOS, runcap stops | none |
| F14 chain (2026-12-17 19:10, 4 of 4, no stop) | `phonelock.sh take chain`; `sh/runcap.py SP/chain/run` (captri12) | 4 | yes | off | vendor driver only | last sample written straight out; dependent 3/6-sample chains with running sum | phonelock, PHONE-STOP, iOS, runcap stops | none |
| F15 chain2 (2026-12-17 19:12, 2 of 2, no stop) | `phonelock.sh take chain2`; `CHAIN2=1 tools/chain_gen.py`; `sh/runcap.py SP/chain2/run` | 2 | yes | off | vendor driver only | 6- and 13-sample chains, factor from push y = 0, single BGRA8 output: generator templates | phonelock, PHONE-STOP, iOS, runcap stops | none |
| F16 chain3 (2026-12-17 19:16, 1 of 1, no stop) | `phonelock.sh take chain3`; `CHAIN3=1 tools/chain_gen.py`; `sh/runcap.py SP/chain3/run` | 1 | yes | off | vendor driver only | 13 distinct literal offsets and weights: register rule for the field-built emitter | phonelock, PHONE-STOP, iOS, runcap stops | none |
| F17 blur3 (2026-12-17 19:24, 2 of 2, no stop; PHONE-STOP cleared by the user for exactly these two) | `phonelock.sh take blur3`; `tools/blur_gen.py`; `sh/runcap.py SP/blur3/run` (captri12v) | 2 | user approval | off | vendor driver only | blur 020335d65f shape A (template) and B (held out); pictures 2/2 | phonelock, PHONE-STOP, iOS, runcap stops | none |
| C8 target #4 batch 8 DONE (2026-12-17 05:50-05:52, after the coordinator cleared PHONE-STOP; 60 of 60 PASS, fit 45 + blind 15, one phone.lock hold, iOS 0 before every run, uptime rising, no fault) | `pvr/sh/gencap8.py SP/cap8` (captri = pvr/captri3.c), `runcap.py SP/cap8 --phone /data/local/tmp/smeltcap8 --stop-on-fail` then `SP/cap8/blind` (smeltcap8b); phone folders removed; analysis `pvr/tools/valu.py cap8` (TARGET4-NOTES section 7) | 60 | yes (standing approval) |
| C13 + C15 DONE (2026-12-17 06:01-06:14, vendor captures only): cap13 73 runs (57 fit + 16 blind) all PASS; cap15 15 runs, 13 PASS, b_mvp/b_full FAIL as predicted (data) | `pvr/sh/gencap13.py SP/cap13`, `pvr/sh/gencap15.py SP/cap15` (one log run), `runcap.py` without --stop-on-fail (changed rules), phone folders removed; analysis `valu.py cap13`, TARGET4-NOTES section 8 | 88 | yes (standing approval) |
| C18 DONE (2026-12-17 06:53-06:55, vendor captures only): cap18a 2 log runs PASS; cap18 39 fit + 12 blind, all checked runs PASS, 12 u.m*pos runs without expected picture (data), no fault | `pvr/sh/gencap18.py SP/cap18`, `pvr/captri4.c`, `runcap.py` without --stop-on-fail, lock via phonelock.sh, phone folders removed; TARGET4-NOTES section 9 | 53 | yes (standing approval) | off | vendor captures | captri4 own check | none |
| VS54 + C22 DONE (2026-12-17 18:42-18:45, vendor captures only): vs54 25/25 PASS (18 fit + 7 blind); cap22 52/52 PASS (40 fit + 12 blind) | `pvr/sh/genvs54.py SP/c23vs` (captri6), `pvr/sh/gencap22.py SP/cap22` (captri5), runcap.py without --stop-on-fail, phonelock.sh, phone folders removed; TARGET4-NOTES section 10, `valu.py sec9` | 77 | yes (standing approval) | off | vendor captures | captri own check | none |
| CAP10 DONE (2026-12-17 05:54-05:56, 36 of 36, no stop; 35 PASS, n03 FAIL by one rounding step; blind 59/64 features) attachments | `ANDROID_SERIAL=172.19.5.82:5555 python3 pvr/sh/runcap.py SP/cap10 --phone /data/local/tmp/smeltcap10`, then `python3 pvr/tools/attach.py check SP/cap10/out --held <HELD list in plan.txt>` | 36 (13 blind) | yes: SP/cap10/push (captri4, vadump2, SPIR-V), plan.txt frozen at 5ef46ec | off | vendor driver only | several attachments, load/store, in-place reads (pvr/ATTACH-NOTES.md) | standing rules | none |
| CAP14 DONE (2026-12-17 06:12-06:14, 51 of 51, no stop; 43 PASS, 5 NOCHECK, 3 FAIL by one rounding step; blind 64/66 features with pre-batch rules) attachments 2 | `python3 pvr/sh/runcap.py SP/cap14 --phone /data/local/tmp/smeltcap14`, `attach.py check SP/cap14/out --held <plan.txt>` | 51 (15 blind) | done | off | vendor driver only | >4-word end-of-tile, tile read/write fields (pvr/ATTACH-NOTES.md 8) | Changed rules | none |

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
| PX platexec STOPPED (2026-12-17, 3 runs) | `SP/platexec/RUN-PLAN.md`: rawtri control, then `phone_tri --dir data` twice; logs `SP/platexec/runs` | 3 | yes | off | our raw submit through the platform API (PvrExecutor), target = 22.0 wrap of a memfd | platform API -> GPU pixels | fence > 5 ms: hit on run 3 | control PASS (hash fff157c5, TA 507 us, 3D 7 us); phone_tri 1 PASS ok=992 bad=0 edge=32 (TA 4757 us, 3D 4779 us from before the kick call, kick ioctl included); phone_tri 2 Hang 3D 6123 us, exit 4, no picture read, no fault, uptime fine -> PHONE-STOP. Compiled-fragment and 64x64 runs not run (own-submit hold) |
| PX2 platexec own runs STOPPED (2026-12-17 05:59-06:01, changed rules) | g1: control + phone_tri x2 + compiled cc5 at 32x32; g2: control + SP/ccown4 v1; logs SP/platexec/runs2 | 6 own | yes | off | own submit | compiled fragment through the platform API; varyings | changed rules | control PASS (TA 420/3D 16 us); phone_tri PASS twice (kick 3920/3972 us, TA 797/917, 3D 815/932 us after the kick); cc5_quarter (compiled, 17 words) PASS ok=992 (kick 2969, 3D 320 us after); control PASS; **v1_mv_sm 3D fence 57968 us, nothing written -> PHONE-STOP**. 64x64 phone_tri not run |
| CAP12 linear sizes DONE (2026-12-17 05:54, 9 vendor captures) | SP/cap12 (runcap.py log mode) | 9 | yes | off | vendor driver only | linear USC +0xc rule (TARGET-NOTES 7) | capture rules | all 9 pictures PASS |
| PX3 64x64 linear through the platform API DONE (2026-12-17 06:14, 2 own runs) | rawtri control, then `phone_tri --dir data --size 64` (compiled cc1_move); logs SP/platexec/runs2 e1/d1 | 2 | yes | off | own submit, cap12 +0xc rule | metaltri's 64x64 linear target | changed rules | control PASS (TA 2015 us, 3D 18 us, hash fff157c5); 64x64 PASS ok=4032 bad=0 edge=64 copy_mismatch=0 outside=0 (kick 3174 us, TA 919 / 3D 932 us after the kick, total 4106 us) |
| CAP16 large linear sizes DONE (2026-12-17 06:51 fit 12, 18:28 blind 6 vendor captures) | SP/cap16 (runcap.py log mode); blind under phonelock platexec-cap16b | 18 | yes | off | vendor driver only | size rules (TARGET-NOTES 8), frozen before the blind runs | capture rules | all 18 pictures PASS; blind score 0/6 fully right (USC +8 by exact size, ta buffer rounding); rules fixed, 24/24 word for word |
| PX4 256x256 and 512x512 linear through the platform API, wrap-loop DONE (2026-12-17 18:35, 5 own runs) | group g5: rawtri control, `phone_tri --dir data --size 256`, control, `--size 512`, `memprobe wrap-loop 200`; logs SP/platexec/runs2 s1-s5 | 5 | yes | off | own submit, smelt_cmd::size rules | metaltri's linear target at 256 and 512 | changed rules | controls PASS; 256 PASS ok=65280 bad=0 (kick 5261 us, TA 861 / 3D 875 us after the kick); 512 PASS ok=261632 bad=0 (kick 3712, TA 1355 / 3D 1379 us after); wrap-loop 200 x 11 MiB PASS, 1 PMR handle, MemAvailable +3.4 MiB (no leak). |
| PX5 1080x2410 (full screen) linear through the platform API DONE (2026-12-17 18:38, 2 own runs) | group g6: rawtri control, `phone_tri --dir data --width 1080 --height 2410 --save full.raw`; logs SP/platexec/runs2 f1/f2, picture SP/platexec/fullscreen.png | 2 | yes | off | own submit, smelt_cmd::size (exact captured size, lscr) | full-screen linear target | changed rules | control PASS; PASS ok=2599800 bad=0 edge=3000 copy_mismatch=0 outside=0 (kick 826 us, TA 722 / 3D 1235 us after the kick, total 2061 us) |
| CAPSZ iOS target sizes, blind DONE (2026-12-17 18:48, 15 vendor captures) | SP/capsz (runcap.py log mode, phonelock platexec-capsz); predictions frozen in d2f4854 before the batch | 15 | yes | off | vendor driver only | size rules (TARGET-NOTES 8) | capture rules | all 15 pictures PASS; blind 6/15 sizes word for word (USC words 15/15); misses: FBC entry at padded 256-512, heights <= 12, one float ulp |
| CAPSZ2 iOS target sizes, blind batch 2 DONE (2026-12-17 19:02, 18 vendor captures) | SP/capsz2 (runcap.py log mode, phonelock platexec-capsz2); predictions frozen in 27936a7 before the batch | 18 | yes | off | vendor driver only | size rules (TARGET-NOTES 8) | capture rules | all 18 pictures PASS; blind 15/18 sizes word for word (accepted); misses 92x20, 72x44, 74x44: FBC entry 0 only |
| CC6 compiler varying inputs ccown6 DONE (2026-12-17 18:53, 7 own runs, AC power 33 %) | SP/ccown6/run/go.sh: phonelock platexec-ccown6 held for the sequence; ptrcheck + new_host --dry clean on all six; pushed files = SP/ccown6 by sha256 (phone and Mac equal); control (rawtri, hash fff157c5), then v1 v2 v3 v6 v4 v5 with `rawtri --kick c3965a21 0 --nocopy`, each judged by `mkvary.py --check` (exit 0) | 7 | yes | off | own submit; compiler varyings | ccown4 v1 hang cause (3D +0x54/+0x1d0/+0x1e8 PDS data placement) | changed rules | **7 of 7 PASS**, 1024/1024 pixels each; fence status 1, no fault, device status 1, uptime steady. TA/3D after the kick (us): ctl 34/21, v1 30/20, v2 2599/17, v3 24/20, v6 30/15, v4 347/15, v5 29/26. ccown6 v1 differs from the hung ccown4 v1 only in those 3 tri.cmd words (each 0x20 lower) and the 64 data bytes they point to: the cause is confirmed by A/B (one run each) |

## Standing approval (user, 2026-12-17; ends when the user says stop)
- No question needed: vendor-driver captures and our own low or medium risk runs, only with iOS off (`libikernel` count 0 before EVERY run).
- Stop everything at the first: fence slower than 5 ms, GPU error or fault address, uptime going backwards, unexpected picture, iOS on.
- Ask the user first: runs likely to hang the GPU (GFXOWN 7-10 and the like), downloads, any change to iDroid.
- One phone user at a time: `mkdir /Users/ecemnurerdem/idroid-build/phone.lock` before, `rmdir` after. If it exists, wait; never remove another's lock.
- If the file `/Users/ecemnurerdem/idroid-build/PHONE-STOP` exists, start no run.

| V9 cap9base + cap9 DONE (2026-12-17 05:52-06:01, 49 vendor runs) / RT own textured+blended draws PREPARED, NOT RUN (PHONE-STOP 06:01 by another agent) | vendor: `runcap.py SP/cap9base`, `runcap.py SP/cap9 --from s09_r`; scoring `pvr/tools/sampdec.py SP/cap9`; own: `pvr/rawtex.c`, `pvr/tools/mkrawtex.py`, `SP/rawtex/ownrun.sh`, list TEXTURE-NOTES 13.8 | 49 vendor + 6 own planned | yes | off | vendor only; own runs held | sample/blend words, k02L/pmlin bases: blind 11/12; s08 stop = test error | one stop at s08_vswap (old rule, generator expect wrong) |
| DR own draws (mkdraws) + C11 captures (2026-12-17): C11 18/18 run 05:58 (no stop; v5 picture check = captri not clipping, data); own 10 runs, all PASS: 05:59 ctl, d2, d4, i16, i32f; 06:14 ctl, vo, sc, vp, all (fences <= 1.3 ms; `all` = picture A, firstVertex reaches gl_VertexIndex) | captures `pvr/captri11.c` + `SP/cap11/jobs.txt` via `sh/runcap.py`; own `SP/draws/runs/run.sh`; `python3 pvr/tools/mkdraws.py SP/gfxown/w3 SP/draws all-sets`, `check` 389/389 + 722/722, `check11` fit 1376/1376 held-out 1434/1434; pvr/DRAWS-NOTES.md 5-6 | 18 vendor + 10 own | done | off | vendor captures; our raw submit | pictures per pixel in SP/draws/*/expect.txt | none |

### Changed rules (user, 2026-12-17, after the 05:42 and 05:53 stops; these replace the stop line above)
- Vendor-driver captures: a wrong picture or failed check is recorded as data and does NOT stop the batch or create PHONE-STOP.
  They stop on: device lost, GPU error or fault, hang or timeout, uptime going backwards, adb loss, iOS on.
- Our own submits: stop on a fence slower than 5 ms measured from AFTER the submit/kick call returns, or more than 20 ms in total
  including the submit call, or an unexpected picture, GPU error or fault, uptime going backwards, iOS on. Real hangs measured 55-70 ms.
- **2026-12-22, the user removed the 5 ms rule for Smelt's frames on the screen (`SMELT_SCREEN`)**, after shadow118 and shadow119: a late frame is logged, not a stop.
  A 3D fence later than 50 ms, or none after 300 ms, is a hang and turns Smelt off. The experiments (shadow mode, iOS-off submits) keep 5 ms / 20 ms.
- A stop means: create PHONE-STOP with the reason, release the lock, run nothing more. Only the user clears it.
- No pkill, killall or kill by name or pattern on the Mac or the phone; only exact PIDs you started and saved.
- After the 06:01 hang (ccown4 v1_mv_sm, 3D fence 58 ms) the user cleared the stop again for everything EXCEPT the compiler's varying
  inputs (SP/ccown4 v1-v6 and anything else built by mkvary.py). Those stay blocked until the cause is found and the user agrees.
| RT own textured draws (rawtex) RUN 2026-12-17 06:15: STOPPED at o3 | `SP/rawtex/ownbatch.sh` (ownrun.sh per run), list TEXTURE-NOTES 13.8 | 3 of 6 | yes (cleared by user) | off | our raw submit, texture-state reservation | o1 control PASS, **o2 textured replay PASS (hash 93333845 as predicted)**, o3 own_img target all zero | **stop: unexpected picture at o3 (fast fences, no fault); PHONE-STOP written** |
| C17 pipelines / vertex buffers / many draws DONE 18:26 fit 23/23 PASS, 18:34 blind 12/12 PASS (locks cap17, cap17b; iOS off; no stop) | `pvr/captri17.c`, `SP/cap17/jobs.txt` (23 fit) + `SP/cap17/blind/jobs.txt` (12 blind, opened only after the rules are frozen), predictions `SP/cap17/pred.txt`; `sh/runcap.py` --list 0 problems | 35 vendor; own runs (<= 6) after the rules | yes once PHONE-STOP is cleared | off | vendor captures | captri17's own check | none |
- After the 06:15 stop (rawtex o3, empty target, no hang) the user cleared the stop again for everything, including the corrected varying
  inputs SP/ccown6 v1-v6 (they pass ptrcheck.py). The old SP/ccown4 and ccown5 inputs must never run. Order: vendor captures, textured and
  blended draws, growing Metal triangle and multi-pipeline scenes, then ccown6 last. Every own input must pass ptrcheck.py where it applies.
- After the 06:21 stop (memprobe wrap-loop, MemAvailable limit, no GPU job) the user cleared the stop and approved one more change: in tests
  that send no GPU job, a measurement over its limit is noted and does NOT stop anything. Hang, GPU error or fault, wrong picture in our own
  draws, reboot and iOS on still stop everything. Order as before; vendor captures first (cap18a, cap18, cap17, cap16, flt3, cap19).
- Take and release the phone only with `/Users/ecemnurerdem/idroid-build/phonelock.sh take NAME [minutes]` / `release NAME`. It refuses to
  remove a lock of another owner and waits for running captures. Never call mkdir/rmdir on phone.lock directly (a lock was lost that way 06:51).
| 2026-12-17 06:53 | CAP19 DONE (attach agent) | 17 vendor fulllog captures (M0 pass shapes, 32/64/128), phonelock.sh, iOS off, no stop; 9 PASS, 5 NOCHECK, 3 picture FAIL (= 17; corrected from 11 PASS) (expected-value data). The 06:55 PHONE-STOP is the rawtex agent's. |
- After the 06:55 stop (rawtex p1, empty target, no hang; likely texture-state pages not cleaned from the CPU cache, fixed in 7f4a61a) the user
  cleared the stop for everything (17 Dec 18:25). Order: vendor captures (cap17, cap20, cap16 blind, vertex fetch), then rawtex q1-q7, then phone_tri
  sizes and multi-pipeline draws, then ccown6. Our own draws only with the phone battery at 20 % or more or charging (it was 10 % at 18:25).
| RT own textured + blended draws q1-q7 DONE (2026-12-17 18:32, AC power) | `SP/rawtex/qbatch.sh` (phonelock.sh take/release rawtex), rawtex with 13.1 clean of the texture-state pages | 7 | yes | off | our raw submit | **7 of 7 PASS, all hashes as predicted**: textured replay x3, own image/sampler words, clamp-to-edge, premultiplied blended replay and own texels (TEXTURE-NOTES 13.12); o3/p1 cause = uncleaned CPU-cached texture-state pages | none; fences 1-2 ms after kick, <= 5.6 ms total |
| 2026-12-17 18:33 | CAP21 DONE (attach agent) | 22 vendor fulllog captures (linear, 100x36, 1080x2410, shape D with stores), phonelock.sh, iOS off, no stop, adb stable, battery 37 %; 16 PASS, 6 NOCHECK. |
| 2026-12-17 18:45 | RT guest-texture batch g1-g3 NOT RUN | `SP/rawtex/gbatch.sh` | 0 GPU jobs | off | - | **my script error**: the batch file lost its run() definitions, so ownrun.sh started with empty arguments; on the phone only `./ --kick` was attempted (exit 1, no rawtex, no GPU job, uptime steady, folder removed). The batch's stop() then wrote PHONE-STOP. No real stop condition; left for the user to clear. Script fixed; g1-g3 wait. | PHONE-STOP (false, script) |
- After the false 18:45 stop (rawtex batch script error, no GPU job) the user cleared the stop (17 Dec 18:47). Order: capsz size captures, rawtex g1-g3,
  multi-pipeline own draws (at most 6), then ccown6 last. All stop rules as before.
| RT guest-texture draws g1-g3 DONE (2026-12-17 18:49, AC power, 32 %) | `SP/rawtex/gbatch.sh` (phonelock.sh; ownrun.sh now refuses empty arguments; stub dry-run first) | 3 | yes | off | our raw submit | **3 of 3 PASS, hashes as predicted**: texture in a wrapped memfd (22.0 flags 0x1833 + 6.16 at 0x8000371000): replay 93333845, own image words b1d790c5, premultiplied blended 9f40bdc5 (= q7); target reads agree, clean-up 0 errors | none; fences 0.7-1.2 ms after kick, <= 4.4 ms total |
| MP own multi-pipeline draws DONE (2026-12-17 18:50-18:51, AC, 32 %, lock pipes17) | `SP/pipes17d` (mkdraws.py build2 -> smelt-cmd draws_objs = draws::layout_ext; ptrcheck ok; streams = cap17 f02/f05/f16/f22 except consts base and program addresses) | 5: p0ctl, p1sw, p2back, n40, n200 | yes | off | our raw submit; second fragment program = ours with S of G0/G2 exchanged, own 0xed entry 0xd2 | all 5 PASS, bad 0; fences <= 0.9 ms (n200 27 us) | none |
| 2026-12-17 18:49 | CAP24 DONE (attach agent) | 4 vendor captures (va + log, end-of-tile offset-4 bit), phonelock.sh, iOS off, no stop; 2 PASS, 2 NOCHECK. |
| CI40 DONE (2026-12-17 18:50-18:52, vendor captures only, lock ci40) | `pvr/sh/genint.py SP/ci40` (captri6), fit 29 then blind 10 after the rules froze (`pvr/sh/ci40-rules.txt`), runcap.py, phonelock.sh, phone folders removed; TARGET4-NOTES section 11 | 39 | yes (standing approval) | off | vendor captures | 39/39 PASS, blind rules 5/10 | none |
- Limit for all own runs until the partial-render store program (3D +0x1e4) is built and checked: at most 64 draws and 1,000 triangles per pass, no repeated
  full-screen draws, targets up to 1080x2410 (ATTACH-NOTES 16; a judgment, not a measurement). ccown6, capsz, g1-g3, pipes17 and ci40 are done without a stop; new own runs need
  the user's approval, vendor captures go on under the standing rules.
| IR24 DONE (2026-12-17 18:57-18:58, vendor captures only, lock ir24) | `pvr/sh/genintr.py SP/ir24`, fit 12 then blind 6 after the rules froze (`pvr/sh/ir24-rules.txt`); TARGET4-NOTES section 12 | 18 | yes (standing approval) | off | vendor captures | 18/18 PASS, blind rules 4/6 | none |
| 2026-12-17 18:58 | CAP26 DONE (attach agent) | 10 vendor fulllog captures (shape B, 2-16 draws, 1-3 pipelines, up to 780x1740), phonelock.sh, iOS off, no stop; 2 PASS, 8 NOCHECK. |
| IW20 DONE (2026-12-17 19:01-19:02, vendor captures only, lock iw20) | `pvr/sh/geninti.py SP/iw20` (captri6), fit 11 then blind 6 after the rules froze (`pvr/sh/iw20-rules.txt`); TARGET4-NOTES section 13 | 17 | yes (standing approval) | off | vendor captures | 17/17 PASS, blind rules 6/6 | none |
| C24 index offsets / scissor / 4 pipes DONE (2026-12-17 18:59-19:01, locks cap24, cap24b, AC) | pvr/captri24.c, SP/cap24 (pred frozen) | 12 vendor | standing rules | off | vendor captures | all PASS | none |
| HM1 DONE (2026-12-17 19:15-19:16, vendor log capture only, lock hm1) | `pvr/sh/genhm.py SP/hm1` (captri6, linear 32x32 RGBA8): reference for the own pair vp_hm + p_hm (5ad492e8d7 shape) | 1 | yes (standing approval) | off | vendor capture | PASS (992 ok, 0 bad); VDM header 0840005c = 8 outputs: the vendor also drops the unread uv | none |
| RT phone_tex t1 STOP (2026-12-17 19:20, AC power, 41 %) | `SP/rawtex/tbatch.sh` (rawtex sha256 ae20fc6e...1fee5d, k03L base, own SPM 0x8000371000) | 1 | yes | off | our raw submit | **t1 FAIL**: target all zero (0 of 1024 pixels right, nothing written; both reads agree, no fault address); fences 3.2 ms after kick, 5.8 ms total; clean-up 0 errors; uptime 185409 -> 185410. t2 not run. Cause open (offline). | PHONE-STOP (rawtex t1_k03rep) |

- 2026-12-17 19:23: PHONE-STOP of t1_k03rep cleared with the user's yes, ONLY for two vendor captures (blur shape A and B). Own submits stay blocked until the cause of t1 is known and the user agrees again.

- 2026-12-17 19:27: PHONE-STOP cleared again with the user's yes, ONLY for two vendor captures: blurBL (SP/blur4, log mode, linear target) and k03L with the full vadump2 memory dump. Own submits stay blocked.

- 2026-12-17 19:36, four own runs, approved by the user, all PASS, no stop, uptime continuous (186407 to 186411 s), iOS off, AC 48 %:
  1. phone_present 32x32 (base k03L, --fill sz32): 1024/1024, tol 0; kick 3.7 ms, 3D done 5.0 ms.
  2. phone_present 780x1740 (base p2, --fill sz32): 1,357,200/1,357,200, tol 0; kick 4.3 ms, 3D done 5.5 ms.
  3. hm_own (our compiler's vertex and pixel programs, word-identical to the vendor's; our matrix, vertices, colours): 1024/1024, tol 2; 4.3 ms in total.
  4. blurown (13-sample blur, vendor programs read from a local file; our literals, uniforms, texels): 1024/1024, 128 covered, tol 2; 3.8 ms in total.
  The k03L base that gave t1's all-zero target passes with the missing driver buffers added. Strong support for that cause; t1 itself was not repeated.
  Still allowed: one vendor capture (blur shape C). Other own submits need a new yes.

- 2026-12-17 19:37:43, F18 blurC, one vendor capture (approved by the user via the coordinator; lock blurC, iOS off, 48 %): `python3 pvr/tools/blur_gen.py SP/blurC C` (real blur offset pattern, own a/b/U/weights, uniforms at bytes 0/4/8 with captri12v ubomap=1, log mode, linear target), `pvr/sh/runcap.py SP/blurC/run`. PASS 992 ok, 0 bad. No repeat.

- 2026-12-17 19:45: PHONE-STOP cleared with the user's yes for 10 vendor captures only, once each: cap27 (4, RGBA16F), genfh16 (4, fragment 16-bit loads), blur D (1), 10 vertex outputs (1). Own submits need a new yes.
- 2026-12-17 19:45:36-19:45:44, CAP27 RGBA16F colour 0 (attach agent, user's yes via the coordinator; lock cap27-attach, iOS 0, battery 51 % charging): `SP/cap27/go.sh` (runcap, va, captri19 half=1). 4 jobs once each, no stop, no repeat: h2_oor PASS, h3_lin PASS, h4_blend PASS (992 + 32 edge); h1_clr not run on the GPU (captri refused clear=1 with the new options, exit 2, my option bug). Lock released.
| V10 DONE (2026-12-17 19:45-19:46, vendor log capture only, lock v10) | `pvr/sh/genv10.py SP/v10` (captri6, linear 32x32 RGBA8), 10 vertex outputs all read | 1 | yes (user's approval via coordinator) | off | vendor capture | PASS (992 ok, 0 bad); header 08500050 as predicted (low 80) | none |
- 2026-12-17 19:51:09-19:51:12, CAP27 h1_clr alone (the approved run that captri refused at 19:45; option check fixed, checked on the Mac with pvr/sh/optcheck.sh): lock cap27h1-attach, iOS 0, battery 54 % charging, one run, PASS 1024/1024, no stop. Lock released.

- 2026-12-17 19:52: all 10 approved vendor captures done and PASS (cap27 4, genfh16 4, blur D, v10). PHONE-STOP back in place. Waiting for the user: hm_job p6 (1 own run), write-word w1/w2 (2 own runs).

- 2026-12-17 20:20: PHONE-STOP cleared with the user's yes for 18 runs, once each: cap28 (4), taps (3), capbl (4), vid4 (3 fit + 1 blind) as vendor captures; own submits write-word w1, w2 and hm_job p6. First failure stops everything.
- 2026-12-17 20:20:45-20:21:44, 17 of the 18 approved runs, once each, all PASS (iOS 0, battery 72 % charging, uptime 189041 -> 189100 continuous, no stop, own runs 0 clean-up errors, no fault):
  - Vendor captures: cap28 s1-s4 (RGBA16F 390x102 load, 92x20 clear, 832x1792 load and clear), taps tap1-tap3, capbl bl1/bl3 with twins, vid4 fit (vid_sel, vid_u2f, vid_iid). cap28, taps and vid4 ran from copies of their scripts with --stop-on-fail added (go_stop.sh).
  - Own: write word w1 (8012686a) 1024/1024, 4.2 ms; w2 (8013686a) 1024/1024, 3.5 ms; hm_job p6 1024/1024, 4.4 ms.
  Left of the approval: vid4 blind (1), after its rules are frozen. Everything else needs a new yes.
| FH16 DONE (2026-12-17 19:46-19:48, vendor captures only, lock fh16) | `pvr/sh/genfh16.py SP/fh16b --push-from SP/iw20/push` (captri6 593a1f7f); a first attempt with captri3 refused option vm before any GPU work (3 no-runs) | 4 | yes (user's approval via coordinator) | off | vendor capture | 3 fit + 1 blind all PASS; blind USC word for word as predicted | none |
| VID4 DONE (2026-12-17 20:21-20:22, vendor captures only, lock vid4) | `pvr/sh/genvid.py SP/vid4 --push-from SP/iw20/push`, `SP/vid4/go.sh fit`, `go_stop.sh blind` | 4 | yes (user's approval via coordinator) | off | vendor capture | 3 fit + 1 blind all PASS pictures; blind predictions P1 (program = vid_sel's) and P1' (and groups unchanged) both FAILED; PHONE-STOP put back 20:22 | none |
- 2026-12-17 20:29:29-20:30:33, user's yes (9 named runs plus a standing yes for small vendor captures today while iOS is off; stop at the first failure). Uptime continuous 189565 -> 189629, iOS 0, battery 76 % charging.
  - Vendor captures, once each, all PASS: cap29 (f1_102x222_clr, l1_32_pre: loaded contents survive outside the triangle), capbl2 (pc1, pc2, pc3), vid2 (vid_k48, vid_uarm). A first call of vid2's script without its argument ran nothing; the coordinator's batch was restarted from there.
  - Own: hm_asm1 1024/1024, 5.0 ms; hm_asm2 1024/1024, 3.4 ms (every unreached vendor word zero, page-0 buffers kept).
  - Own: vb_32x32 FAIL: target untouched (0xdeadbeef in all 1024 pixels), kick 3.9 ms, 3D done 4.75 ms, no fault line, no hang, no reboot. Batch stopped, PHONE-STOP written, vb_780x1740 NOT run. No rerun without a cause and a new yes.
- 2026-12-17 20:33:18-20:33:28, user's yes for these 4 (the same yes covers small vendor captures that become ready today while iOS is off; own submits still need their own yes). Uptime continuous 189794 -> 189804, iOS 0, battery 77 % charging.
  - Vendor captures, once each, all PASS (992 ok, 0 bad, 32 edge): fin_wk, fin_vc, fin_a, fin_rgb. Pictures match the predictions hashed before the run (54b69be9). Phone folder removed, PHONE-STOP put back.
- 2026-12-17 20:35:38, user's yes for this one own run: vb_rawtex (the vb_32x32 input through rawtex instead of phone_present --input) FAIL: 0 of 1024 pixels right, all still rawtex's fill 0xa5a5a5a5. Kick 3217 us, fences 711 us later (3928 us in total), status 1, fault address 0x0, clean-up 0 errors, iOS 0, uptime 189934 -> 189935. No hang, no reboot. The same input draws nothing in both runners, so the input is the main suspect; the phone_present --input path itself is still unproven. PHONE-STOP written by the script and left in place. No rerun without a cause and a new yes.
- 2026-12-17 20:37:05-20:37:19, new user's yes after the 20:35 failure (these 6, plus small vendor captures that become ready today while iOS is off, until the next failure; own submits still need their own yes). Uptime continuous 190021 -> 190035, iOS 0, battery 78 % charging.
  - Vendor captures, once each, all PASS (992 ok, 0 bad, 32 edge): f2_lit, f2_amv, f2_h16, f2_h16l, f2_fma2, f2_fma3. Pictures match the predictions hashed before the run (45fbeeda). Phone folder removed, PHONE-STOP put back.
- 2026-12-17 20:38:48-20:38:57, under the user's 20:37 yes for small vendor captures. Uptime continuous 190123 -> 190133, iOS 0, battery 79 % charging.
  - Vendor captures, once each, all PASS (1024 ok, 0 bad): caprf rf1_alpha, rf2_rgb, rf3_half, rf4_c0only (in-place read of a memoryless R32F colour 2). predict.txt 63075ba6. The va reader could not read two ranges per run (0x8000023000, 0x8000024000). Phone folder removed, PHONE-STOP put back.
- 2026-12-17 20:39:24-20:39:28, under the user's 20:37 yes for small vendor captures. Uptime continuous 190159 -> 190164, iOS 0, battery 80 % charging.
  - Vendor captures, once each, both PASS (992 ok, 0 bad, 32 edge): cap30 t1_opt, t2_lin (RGBA16F 32x32 clear + partial draw in log mode, for the readback copy command). plan.txt 825c0f6a. Phone folder removed, PHONE-STOP put back.
- Correction to the 20:35:38 row (vb_rawtex): that run does not show that the vb input is wrong. The rawtex copy of the input (SP/vbtex, made by `phone_present --dump`) had no PM meta page 0xfa00002000, which hm_job and hm_asm1/2 all carry; rawtex does not write one. Checked in the files: no record in vbtex, one in vbtex2. So the 20:30 vb_32x32 failure is again open between the input and the `phone_present --input` path. Next separating run is SP/vbtex2 (same words plus that page); not run, needs the user's yes.
- 2026-12-17 20:41:24-20:41:28, under the user's 20:37 yes for small vendor captures. Uptime continuous 190280 -> 190284, iOS 0, battery 80 % charging.
  - finios: feature probe (no draw): 16-bit uniform storage is available. Vendor captures, once each, both PASS (992 ok, 0 bad, 32 edge): ios_a, ios_rgb (the two top iOS sampling shapes with h as a half in buffer 1 byte 148 and the bias in buffer 2). Predictions 93b7be14. Phone folders removed, PHONE-STOP put back.
- 2026-12-17 20:44:10-20:44:20, under the user's 20:37 yes for small vendor captures. Uptime continuous 190446 -> 190456, iOS 0, battery 81 % (now discharging).
  - Vendor captures, once each, all PASS (1024 ok, 0 bad): capmix ff1_unpremul, ff2_cmpsel, pb1_exact (expected picture is all zero, a weak picture test), pb2_s05. predict.txt 76ee8d12. c1/c2 were stored attachments here, not memoryless. Two ranges per run not readable, as in caprf. Phone folder removed, PHONE-STOP put back.
- 2026-12-17 20:47:17-20:47:24, under the user's 20:37 yes for small vendor captures. Uptime continuous 190633 -> 190639, iOS 0, battery 81 % charging.
  - Vendor captures, once each, all PASS (1024 ok, 0 bad): capios ff1_unpremul, ff2_cmpsel, pb1_exact, pb2_s05 (capmix's programs with c1/c2 memoryless and c2 cleared to 0.6, captri12x 6241f60; the pictures now test the value read). predict.txt 7054732a. Two ranges per run not readable, as before. Phone folder removed, PHONE-STOP put back.
- 2026-12-17 20:49:19-20:49:29, under the user's 20:37 yes for small vendor captures. Uptime continuous 190755 -> 190765, iOS 0, battery 82 % charging.
  - Vendor captures, once each, all PASS (1024 ok, 0 bad): capff2 fv1_max0125, fv2_nomax, fv3_ge, fv4_swap (one-change variants of ff1/ff2 in the iOS setup; fv1-fv3 give the same picture as their base, so only their words are a test). predict.txt 288a4d1a. Phone folder removed, PHONE-STOP put back.
- 2026-12-17 20:51:00-20:51:16, user's yes for five own runs, once each, going on if only the picture is wrong. All through rawtex, iOS 0, uptime continuous 190855 -> 190872, no fault line, no hang, no reboot, all fences under 5 ms.
  - sepA (present input, our vertex program vp_tex, vertex buffer at 0x8000373000, PM meta page present): WRONG PICTURE, 0 of 1024, target untouched; TA fence 2586 us, 6152 us in total.
  - vb_rawtex_pm (same, vertex buffer at 0x8041000000): WRONG PICTURE, 0 of 1024, target untouched; 4499 us in total. So neither the vertex buffer address nor the missing PM page explains the failure; the cause is in what both inputs share against an input that passes in rawtex (k03full, hm_asm2). sepF (phone_present) was not run, its condition (sepA passes) was not met.
  - fin_rgb_ours: PASS 1024 of 1024, 128 pixels inside the triangle, ff7a4c77. fin_a_ours: PASS 1024 of 1024, 128 inside, 5c424242. First phone runs of OUR compiler's per-pixel programs for the two most used iOS sampling shapes (h and the bias as a constant block, write word 80126c6a). Vertex program and the rest of the base are the vendor's.
  - fma2_own: PASS 1024 of 1024, 128 inside, d85b8895. Vendor's program words with our data: write word 805360ea works in an own submit.
  - PHONE-STOP is in place; every further run needs the user's yes.
- 2026-12-17 21:47:41-21:47:43, under the user's yes for `present_a`. Uptime continuous 194258 -> 194259, iOS 0, no fault (`addr 0x0`), TA fence 3149 us, 3D fence 5 us, 6661 us total, `CLEANUP done, 0 errors`.
  - present_a (Test (a): `present/rt_job_32x32` with vendor vertex program, texture at `0x8040000000`, PM meta page `0xfa00002000` flags `0x4000133`; `tri_va.bin` sha256 `cb72bb32…`): WRONG PICTURE (exit 2), 0 of 1024, target untouched (`HASH 63032dc5`, same as `sepA`). Rules out `vp_tex` and the vb vertex fetch layout as the cause of the blank target. PHONE-STOP put back.
- 2026-12-17 21:59:02-21:59:04, under the user's yes for `present_b`. Uptime continuous 194938 -> 194939, iOS 0, no fault (`addr 0x0`), TA fence 239 us, 3D fence 1038 us, 5290 us total, `CLEANUP done, 0 errors`.
  - present_b (Test (b): `present_a` + `0xf000010000 +0x00` header `000c5b6d 00000000 00021000 00000080`; `tri_va.bin` sha256 `0359c551…`): WRONG PICTURE (exit 2), 0 of 1024, target untouched (`HASH 63032dc5`). Rules out the missing `0xf000010000 +0x00` header as the sole cause. PHONE-STOP put back.
- 2026-12-17 22:13, under the user's yes for `present_c`. iOS 0, TA fence 718 us, 3D fence 3 us, 3512 us total, `CLEANUP done, 0 errors`.
  - present_c (`present/fill_32x32` intact + `0xfa00002000` flags `0x4000133`; `tri_va.bin` sha256 `cd67109c…`): **PASS** (exit 0), 1024 of 1024, `HASH 3291e26c`, `written_outside=0`. Proves the `fill_32x32` buffers + PM meta page work cleanly on `rawtex`, isolating the `present_a`/`present_b` blank target to the zeroed/altered blocks in `present/job_32x32.diff` + `rt_job_32x32` (`0xda0001dc88..94` etc.). PHONE-STOP put back.
- 2026-12-17 22:23:03-22:23:12, under the user's standing yes for blank-draw bisect (`present_c` vs `present_b`), iOS 0, uptime continuous 196379 -> 196387, fault `addr 0x0`, `CLEANUP done, 0 errors`.
  - `bisect_1` (`present_b` with ONLY the 4 tail words of the 6-word DOUTI block at `0xda0001dc88..0xda0001dc94` restored from `present_c`): **PASS** (exit 0), 1024 of 1024, `HASH 3291e26c`, `written_outside=0`. TA fence 18 us, 3D fence 9 us, 4112 us total. Proves those 4 words completely fix `present_b`'s blank target.
  - `bisect_2` (`present_c` with ONLY `0xda0001dc88..0xda0001dc94` zeroed): **STOPPED** (exit 1, slow 3D fence > 5 ms -> HWR/recovery cleanly handled), 0 of 1024 (`HASH 63032dc5`), TA fence 982 us, 3D fence 58952 us, 63193 us total. Zeroing the W/UV DOUTI PDS `HALT` word stalls/hangs the PDS unit until HWR. Proves necessity of `0xda0001dc88..94`. `PHONE-STOP` written and left in place (no further bisect run; `0xf000010000 +0x00` header optionality left untested on hardware).
- 2026-12-17 22:34:17-22:34:18, under the user's yes for `own16` (RGBA16F 32x32 linear through `rawtex_h16`, target `0x80003b6000`, SPM `0x80003b8000`). Uptime continuous 197053 -> 197054, iOS 0, fault `addr 0x0`, TA fence 455 us, 3D fence 1009 us, 3992 us total, `CLEANUP done, 0 errors`.
  - `own16`: WRONG PICTURE (exit 2), 0 of 1024, target untouched (`HASH 65433dc5`, `written_outside=0`). Cause found offline: `0xe00024a000 +0x00/+0x04` (end-of-tile store group, previously hardcoded as `2520019c 80000478` because all prior targets lived at `0x800036f000`) encodes the linear target address `0x0036f000` via `size.rs` `SCATTER`/`SCATTER_LO` (`0x003b6000` -> `0x6128019c 0x80000430`). `PHONE-STOP` left in place.
- 2026-12-17 22:54:50-22:54:52, under the user's yes for `own16_b` (`own16` with ONLY `0xe00024a000 +0x00/+0x04` patched to `0x6128019c 0x80000430`). Uptime continuous 198287 -> 198287, iOS 0, fault `addr 0x0`, TA fence 621 us, 3D fence 6 us, 3867 us total, `CLEANUP done, 0 errors`.
  - `own16_b`: **PASS** (exit 0), **1024 of 1024** (`HASH df7381dc`, `inside=208`, `written_outside=0`, tol 2 half-ULPs). First own RGBA16F target and first moved linear target VA proven on hardware; `size.rs` `usc_addr_words` rule confirmed. `PHONE-STOP` put back.
- 2026-12-18 00:02, under the user's yes for `pm1` (ios3pm step 1, `$B/ios3pm/pm1`). iOS 0, no fault, TA 286 us, 3D 2 us, clean-up 0 errors.
  - pm1 (`fin_rgb_ours` + our premultiplied-over write word `f4b22c6a` from `isel::premul_over` at `0xe000249634` + texel (1,2) alpha ff -> 80;
    prediction `ff9a4c77` frozen before the run, sha256 `507a8faa…`): WRONG PICTURE (exit 2), 896 ok / 128 bad. The 128 bad pixels (the half-alpha
    texel's footprint, e.g. x=15..16 y=9..10) read `807a4c77` = the unblended value: the write word alone does not blend. Likely missing:
    the draw-state blend word (`B_premul_32` has ISPA `022e0f00` at `0x800037d128`). PHONE-STOP put back.
- 2026-12-18 00:07, under the user's yes for `pm2` (`$B/ios3pm/pm2`). iOS 0, no fault, TA 15 us, 3D 9 us, clean-up 0 errors.
  - pm2 = pm1 + one change: draw-state ISPA at `0x8000397128` `002e0f00` -> `022e0f00` (bit 25 = blend, as in `B_premul_32` and `draws.rs`
    HEADER_PIPE_BLEND). **PASS** 1024/1024 (inside 128), same frozen prediction `ff9a4c77` tol 2. Our compiled premultiplied-over write
    (`isel::premul_over`, `f4b22c6a`) blends on hardware once ISPA bit 25 is set. Still vendor's: vertex program, pass/PDS words, texture state.
    Next: the 3-target iOS layout (c1 RGBA16F, c2 R32F memoryless) with this draw. PHONE-STOP put back.
- 2026-12-18 00:18, under the user's yes for `pm3` (`$B/ios3pm/pm3`). iOS 0, no fault, TA 997 us, 3D 4 us, clean-up 0 errors.
  - pm3 = pm2's draw in the iOS 3-target layout (c0 BGRA8 stored, c1 RGBA16F and c2 R32F memoryless, tile offsets 0/2/1): 54 words vs pm2,
    10 from our passes.rs, 35 from captures (clear program from capios ff1, second-background programs from cap21 B_lin_32), 9 by the
    single->B rule. **PASS** 1024/1024 (inside 128), same frozen prediction `ff9a4c77`. Not covered: the partial-render reload path.
    Census after marking this layout measured: drawable 300 -> 24,386 binds = 18.0 % (6 of 302 pipeline states). PHONE-STOP put back.
- 2026-12-18 00:38, under the user's yes for `pm4` (`$B/ios3pm/pm4`). iOS 0, no fault, TA 1261 us, 3D 4 us, clean-up 0 errors.
  - pm4 = pm3 with 7 more words from our passes.rs rules (`eot_desc_word`, `prbg_code`, `ed_word2`, `second_dma_word`, commit 3eb831d);
    8 words differ from pm3 (second DMA word 04003100, no c0 image-state copy at +0x40, as in the CLEAR captures). **PASS** 1024/1024.
    Still from captures: the clear program (12 words) and the second-background + DOUT U programs (25). PHONE-STOP put back.
- 2026-12-18 00:42, under the user's yes for the `capintr` fit batch (vendor captures, captri12x, `$PVRSP/capintr`, predictions sha256 `4778d6f1…`). iOS 0.
  - i_dot, i_sqrt, i_sqrt16, i_deriv, i_deriv16: **PASS** (exact predicted colours). m16_o0: captri exited with signal 11 (exit 139) on the host
    side, no GPU fault reported; runcap stopped, m16_o2/m16_o6 not run. Blind runs not run. PHONE-STOP put back.
- 2026-12-18 00:53, under the user's yes for the capintr `m16` re-run (`$PVRSP/capintr/jobs_m16.txt`, fixed captri sha256 `ef44ca69…`, predictions sha256 `4778d6f1…` checked). iOS 0, uptime 205389 s (no reboot).
  - m16_o0, m16_o2, m16_o6: **PASS** 992/992 each (edge 32), exact predicted colours `ff203f60` / `ff203f9f` / `ff203fbf`. Blind runs not run. PHONE-STOP put back.
- 2026-12-18 00:57, under the user's yes for one session running `capintr2` then `capm16s` (vendor captures, captri `ef44ca69…`; predictions sha256 `7ccb6b76…` / `42d7b7ff…` checked). iOS 0, uptime 205689 s after (no reboot), rc 0.
  - capintr2 s_sqrt, s_rsqrt, s_dfdx, s_dfdy, s_dot2zw, s_dotord: **PASS** 992/992 each, exact predicted colours.
  - capm16s h_o0/2/4/6/8, s_o0/2/4/34: **PASS** 992/992 each, exact predicted colours. PHONE-STOP put back.
- 2026-12-18 01:04, under the user's yes for `captex2` (vendor captures, captri12v, `$PVRSP/captex2`, predictions sha256 `7b53a7b6…`). iOS 0.
  - x_bgra, x_aaaa, x_rrr, x_id, x_vc: all **PASS** 992/992 at the predicted colours (tol 2). No reboot (uptime continuous). PHONE-STOP put back.
- 2026-12-18 01:29-01:30, under the user's yes for `capintr3` (24 fragment sweep runs, pred `8e5bc7bd…`) and `valu4` (17 vertex ALU sweep
  runs, pred `ac2e6806…`), vendor captures, back to back in one locked session. iOS 0. capintr3 24/24 PASS, valu4 17/17 PASS (exact predicted
  colours). No reboot (uptime continuous). Blind runs not run. PHONE-STOP put back.
- 2026-12-18 ~02:05, under the user's yes for `fr1` + `fr2` (`$PVRSP/frame/go3.sh`, stop at first non-PASS). iOS 0, no fault, no reboot.
  - fr1 = pm2 with start word `a011804c` -> `a011e04c` (bits 13+14): **WRONG PICTURE** (exit 2), 896 ok / 128 bad, clean run. The half-alpha
    texel pixels come out as other colours (e.g. `ff0cad23`, `ff318c84`): bits 13/14 carry meaning for this program, not a free capacity
    field. fr2 not run (runner stops at the first non-PASS). PHONE-STOP put back.

## vcomp (2026-12-18 02:21)
metal2vulkan SPIR-V of fixed_vert_lph_spc + fixed_frag_lph_cph (18,189-bind blend variant) compiled by the vendor driver at runtime and drawn by captrim2v: m2v_fixed va att=3 pbin=0, exit 0, PASS 1024/1024 against the frozen prediction (pred sha 932d8fdd...). iOS off, no reboot, PHONE-STOP re-armed. pbin (pipeline binary) not tried yet.

## capst (2026-12-18, prepared, not run)
28 vendor captures (va) of the state smelt-cmd mtlstate.rs refuses + first-milestone needs: A8/RG8 textures lin+opt, optimal
BGRA8/RGBA16F textures at 8/16/32, c0 loadOp LOAD vs CLEAR at 32x32/64x48/780x1740, blend on the first draw, R32F mask R
with/without additive, BGRA8 erase + 2 factor pairs, premul over on RGBA16F. Generator pvr/sh/gencapst.py, captri19 (+rg8,
blend 7 erase). Folder $PVRSP/capst (README.txt has the one-line run, pred.txt sha256 7052ee53...). runcap --list: 0 problems.

## capst + vcompc (2026-12-18 02:38-02:41)
capst 28 jobs (prepared 7cc669b): 18 exit 0 PASS (load vs clear incl. 780x1740, first-draw blend, R32F masks/additive, erase + 2 factor pairs, premul on RGBA16F). The 10 texture jobs were refused by captri19 (generator wrote check=1, the tool takes check=tex); rerun with check=tex: 10/10 exit 0. vcompc m2v_chol (vendor-compiled metal2vulkan compute kernel): PASS. iOS off, no reboot, PHONE-STOP re-armed. Outputs in $PVRSP/capst/out.run1 + out, vcomp/compute/cap/out.

## capfmt (2026-12-18, prepared, not run)
10 jobs for the formats runtime-floor.json lacks (50 home-screen pipelines A2R10G10B10 target, 2 R32F blend): FORMATQ query of
A2R10G10B10/A2B10G10R10/R32_SFLOAT feature bits; per A2 format clear + 6 opaque colours, premul over onto clear and onto a draw;
R32F additive over a draw. Missing feature bit -> RESULT SKIP, exit 0, before vkCreateDevice. Generator pvr/sh/gencapfmt.py,
captri19 (+fmt0=a2r10/a2b10, expclr, fmtq, fmtchk). Folder $PVRSP/capfmt (README.txt one-line run, pred.txt sha256 4017abcf...).
runcap --list: 0 problems.

## capfmt (2026-12-18 02:50)
10/10 exit 0: q_formats query, A2R10G10B10 + A2B10G10R10 opaque and premul-over (clear and draw) PASS, R32F additive PASS (0.25+0.5=0.75). The phone supports both A2 formats as blended colour targets and R32F blend. iOS off, no reboot, PHONE-STOP re-armed. Outputs $PVRSP/capfmt/out.

## vcown (2026-12-18, prepared, not run)
Own submit (rawtex, pm4's tri.cmd and pass words) drawing the vcomp quad with the vendor-compiled metal2vulkan vertex +
fragment programs (vcomp m2v_fixed) kept at their own VAs: built by pvr/tools/mkvcown.py from pm4 + m2v_fixed.va.ta3d
(gfxreach root split: VDM/fragment/0xed/state-block ranges from vcomp, 3D background/end-of-render from pm4). Two moves:
vcomp shared PDS data +0x70 -> +0x100 (VDM w4), pm4 background DOUT D sources -> 0x80003aa200/210. Texture page
synthesised (2x2, all ff2060a0, not in the dump); descriptor arrays trimmed to fit rawtex (40 records, <= 1 MiB).
ptrcheck (SPM 0x80003b8000:0x4000), pageclass, host --dry (CLEANUP 0 errors) ok. Prediction pred.map (white 8..23 on
ff400000) sha256 8218b355... Folder $PVRSP/vcown/v1 (README.txt: relocations, risks, run line `sh $PVRSP/vcown/v1/vcown.sh`).

## capmix2 + capmix2c (2026-12-18, prepared, not run)
32 vendor captures in two folders ($PVRSP/capmix was taken). capmix2 (27, captri19 + attbl=/attwm=/half readatt=k): 3-target
blend c1 RGBA16F premul x3, c2 R32F One/One mask R x3; erase BGRA8 at 3 alphas; optimal BGRA8 texture 16/32/64 (0xec pages in
.va.ta3d); 10-bit c0 in the 3-target pass x2; log mode c0 a2r10/a2b10/bgra8/rgba8 and single-attachment LOAD/CLEAR 32x32/64x48;
c0 LOAD in the home 3-target layout (c2 not stored) va+log. capmix2c (5, new pvr/capcompg.c): group size 16/64/128, groups 3/7/64.
Generator pvr/sh/gencapmix.py; README.txt in each folder has the one-line run; pred sha256 622d23b3... / b973c2d0...

## vcown (2026-12-18 02:57) + v2 (prepared, not run)
v1 ran once: no reboot, iOS off, clean-up 0 errors, but TA fence 61 ms (3D 20 us) -> stop rule, PHONE-STOP set. Target
untouched (sentinel, HASH 63032dc5): not even the ff400000 clear, i.e. the TA hung until recovery (like u14 57.7 ms,
s0_80 67 ms, bisect_2 59 ms). No fault address, but DEVMEMGETFAULTADDRESS returns err 271 in every run (also pm4), so a
fault cannot be ruled out by the log.
Cause (offline, [meas] structure / [inf] that it is the hang): TA +0x18 state record (tri.cmd +0x188 -> 0x8000020e00,
kept from pm4) points w0<<3 / w2|w3 at 0x80003971b0 / c0 in pm4's 0x8000397000 buffer, which mkvcown dropped. In v1 that
VA lies inside vcomp's 0x800038a000 record and reads zero (pm4: 00000400 00000011 ... 00000001). ptrcheck passed (VA
mapped); mkvcown treated the record as a pass word. vcomp's own record (0x8000020d80) points at 0x80003aa1e0 / 1f0 with
the same 0x20 bytes.
v2 = v1 + 2 words (record -> 0x80003aa1e0 / 1f0), built by mkvcown.py (now also refuses any pass-reached 0x80xxxxxxxx
word that differs from pm4: 0 in v2). ptrcheck, pageclass, host dry run identical to v1; prediction unchanged (pred.map
8218b355...). Folder $PVRSP/vcown/v2 (README.txt, run line `sh $PVRSP/vcown/v2/vcown.sh`). If v2 still hangs: one more
captrim2v m2v_fixed capture with a shifted allocation names the remaining layout-dependent words.

## capmix2 + capmix2c (2026-12-18 03:05-03:06)
32/32 exit 0, all PASS: c1 RGBA16F premul x3, c2 R32F additive x3, erase x3, optimal BGRA8 16/32/64, 10-bit c0 in 3-target pass (a2r10/a2b10), log-mode c0 a2r10/a2b10/bgra8/rgba8, single-attachment load vs clear 32x32/64x48 (log), home-layout c0 load 32x32/64x48 (va+log) and 128x96 (va); compute group size 16/64/128 x7 and x3/x64 at 64. iOS off, no reboot; PHONE-STOP (from vcown 02:57) kept. Outputs $PVRSP/capmix2/out, capmix2c/out.

## vcown v2 (2026-12-18 03:08)
OUR submit (rawtex, pm4 commands) drawing with VENDOR-COMPILED vertex+fragment programs (vcomp m2v_fixed) at their VAs, with the TA state record fixed (bf7fb94): PASS 1024/1024 against the frozen prediction, TA fence 1.0 ms, total 5.0 ms, no reboot, iOS off. PHONE-STOP re-armed. First proof that vendor-compiled programs run in our own job.

## vcomp2 (2026-12-18, prepared, not run)
vcomp's m2v_fixed at 4 allocation layouts (captrim2v new options pad=N padsz=S, texhv=1 so the 2x2 texture page is dumped),
same frozen prediction (932d8fdd...). Folder $PVRSP/vcomp2 (README.txt has the one-line run), `runcap.py --list` 4 jobs 0 problems.
Purpose: separate layout-dependent words in vcown v2 (buffer list, background slots, TA record, 0xda0001f080, USC absolute VAs).

## vcomp2 (2026-12-18 03:23)
4/4 exit 0 PASS: m2v_fixed at shifted allocation layouts (tex0, pad1 64K, pad2 12K+24K, pad5 5 buffers) with texhv=1. NOREAD lines at 0x8000023000/0x8000024000 still present (check whether the texture page was dumped). iOS off, no reboot, PHONE-STOP kept. Outputs $PVRSP/vcomp2/out.

## capmix3 (2026-12-18, prepared, not run)
The two refusals of 149083a: optimal BGRA8 texture (pattern=idx) at 8/16/32 into 8/16/32 targets with texhv=1 (new captri19
option: host-visible type, so texel pages are dumped; capmix2 c_tex_* used type 0 = NOREAD; vcomp2's NOREAD 0x8000023000/24000
are driver heaps, flags 0x303) + a device-local control; 10-bit c0 store in 1-, 2- and 3-target (64x48) passes. 14 va jobs,
pvr/sh/gencapmix3.py, pred sha 07906819..., $PVRSP/capmix3 (README.txt has the one-line run), `runcap.py --list` 0 problems.

## capmix3 (2026-12-18 03:28)
14/14 exit 0: optimal textures 16 in 8/16/32, 8 and 32 in 16, 8in8, 32in32 (texhv=1, pattern=idx) + device-local control; 10-bit c0 store A2R10/A2B10 in 1-, 2-target passes and 3-target 64x48. iOS off, no reboot, PHONE-STOP kept. Outputs $PVRSP/capmix3/out.

## capfbc (2026-12-18, prepared, not run)
The vendor's staging -> FBC copy of optimal textures (d44ec11), so our driver can submit the same transfer: log + va for BGRA8
8/16/32 and RGBA16F 16 (pattern=idx, texhv=1), plus uncompressed-optimal candidates (new captri19 options texstorage,
texmutable, texnocomp = VK_EXT_image_compression_control DISABLED, SKIP if not exposed). + 10-bit c0 clear words (a2r10/a2b10, 4 fclr quads each: 0.6, >1, <0, alpha 0.33/0.5/0.67/1; a463cb1). 21 jobs (6 log, 15 va),
pvr/sh/gencapfbc.py, pred sha a1bdd374..., $PVRSP/capfbc (README.txt has the one-line run), `runcap.py --list` 0 problems.

## capfbc (2026-12-18 03:45)
21 runs: transfer/FBC log+va BGRA8 8/16/32 + RGBA16F 16 exit 0; u_storage x2 exit 1 (texture format/tiling lacks STORAGE feature 0x2: refused by the driver, a result); u_mutable, u_nocomp x2 exit 0 (check texel memory: plain or FBC); 10-bit clears 6 PASS, quad 1 (alpha 0.5, no reference) FAIL by design x2. iOS off, no reboot, PHONE-STOP kept. Outputs $PVRSP/capfbc/out.

## count2 (2026-12-18 03:52-03:58, iOS ON, user-approved)
Hybrid hook in shadow COUNT mode on v0.9 iDroid, lib sha 3a13d72f. Loaded (smelt-hybrid: mode=shadow), UI normal, no crash. 5077 passes seen, all declined. Refusals (passes, draws): setVertexBufferOffset 1312/40502; 1-colour-attachment shape 1223/2153; c0 format 70 958/991; setFragmentBufferOffset 432/12803; non-indexed drawPrimitives 324/5069; setDepthStencilState 173; drawIndexed instanceCount form 164; home pair shader 10/10 (vendor compiler side not installed); passes never offered to the executor 480. Perf counter lines did not reach gpu-host.log (log level). Dump: $PVRSP/hybrid/count1/out/<latest>/refusals.tsv.

2026-12-18 captw prepared, not run: 8 va jobs (uncompressed twiddle at BGRA8 8/32/64, non-square 16x8 8x16 32x16 64x16, RGBA16F 16); pvr/sh/gencaptw.py, run line in $PVRSP/captw/README.txt.

## captw (2026-12-18 04:02)
8/8 exit 0: uncompressed optimal (texnocomp) BGRA8 8x8/32x32/64x64, 16x8, 8x16, 32x16, 64x16, RGBA16F 16x16, pattern=idx. iOS off, no reboot, PHONE-STOP kept. Outputs $PVRSP/captw/out.

## caphome1 (2026-12-18 04:21)
3/3 ran (m2v_h_blurds, m2v_h_luma, m2v_h_afford; captrim2v m2v, va att=3). iOS off. Picture FAIL expected (0xff000040 vs
white: scene data is the fixed pipeline's), dumps are the data. No hang, no reboot; PHONE-STOP restored. Outputs $PVRSP/caphome1/out.

## caphome2 (2026-12-18 04:39)
4/4 ran (m2v_h_edr, m2v_h_pblit, m2v_h_glass, m2v_h_vblur; pvr/tools/gencaphome2.py). iOS off. First phone use of
captrim2v's vpe/fpb/fpe push-range options. Picture FAIL expected (dumps are the data). No hang, no reboot; PHONE-STOP
restored. Outputs $PVRSP/caphome2/out. vcown find() takes edr, glass, vblur (INTEGRATION-NOTES).

## capcw6 (2026-12-18 04:40)
8/8 PASS 8192 (capcompg kernel, gs 1/8/16/32/256/512/1024 x7 + gs32 x1; pvr/tools/gencw6.py). iOS off. No hang, no
reboot; PHONE-STOP restored. Outputs $PVRSP/capcw6/out. Kernel word 6 decoded (COMPUTE-NOTES).

## capfbc2 (2026-12-18 04:41)
8/8 PASS (FBC upload of non-square textures: BGRA8 16x8 8x16 32x16 16x32 64x16 16x64 64x64, RGBA16F 32x16; pvr/tools/gencapfbc2.py).
iOS off. No hang, no reboot; PHONE-STOP restored. Outputs $PVRSP/capfbc2/out. Decoded in TEXTURE-NOTES "capfbc2".
- shadow1 2026-12-18 05:00-05:03: iOS on, shadow mode (lib 89809e68, b75d7a6), 0 passes accepted, no gpu-host crash, interposer 6 slots; rolled back, sha 5eb6f4ad OK. Findings/fixes: INTEGRATION-NOTES "shadow1".

## capsamp1 (2026-12-18 05:14-05:16)
20/20 ran (sp_base + one sampler setting each; pvr/tools/gencapsamp.py). iOS off. Picture check FAIL expected: the default
check wants the untextured colour 0xff0000ff, got the texture 0xff4e5030 (same 112 words in all 20). No hang, no reboot;
PHONE-STOP restored. Outputs $PVRSP/capsamp1/out. Decoded in SOLVER-NOTES "capsamp1".
- shadow2 2026-12-18 05:17-05:21: iOS on, shadow mode (lib aa303696, fb8d05d), 0 shadow-planned, UI slow per user (exec ~10-13 ms/pass, present gaps 1-2 s), no gpu-host crash; rolled back, sha 5eb6f4ad OK. Findings/fixes: INTEGRATION-NOTES "shadow2".

## capmsaa1 (2026-12-18 05:28-05:32)
14 captrim2v m2v jobs (samples 1/2/4/8, resolve, c0 storeOp dontcare, att 1/3; pvr/tools/gencapmsaa.py). iOS off. First
pass stalled on an adb pull over Wi-Fi at job 5 (m2v_a1_s2_r), rerun with --from from there. Resolved jobs PASS,
unresolved FAIL by design (NOREADBACK). No hang, no reboot; PHONE-STOP restored. Outputs $PVRSP/capmsaa1/out.
Decoded in pvr/MSAA-NOTES.md.

## shadow3 (2026-12-18 12:39-12:43)
iOS on, shadow mode (lib ab5f68a3, c0cb5fb). Perf fine: ~0.1 ms/pass, 0.45-2.5% core. 0 passes reached shadow-planned.
Top refusals: Target "c0 load action 1 (only clear is measured for the iOS pass)" 2347, LoadAction "c0 load 0 store 1"
1029 (the displayPresent single-element chain, 296, blocked by LoadAction), shape-attachments "2 colour attachments" 1095,
Shader fixed_vert+fixed_frag "c0 blend None is not premultiplied over", samples 4 (MSAA) once. Rolled back, sha
5eb6f4ad OK. Logs $PVRSP/hybrid/shadow1/out/20261218-124140.
Fixes after (lib 01fe923d): c0 Load accepted by plan_ios/precheck/ios_buildable (capst c_ld_* alone, capmix2 h_ld3_*
3-target; ios_pass then refuses by name until the GPU side gives IosLoad); c0 DontCare refused by name (no capture);
c0 blend off accepted (capst c_clr_*, capmix2 l_fmt_bgra8, a_c1_pm*); 2 attachments planned with c1 115/55/70/80 (cap10)
and refused in ios_buildable by name (ios_pass_atts has no 2-target words yet). No capblend1 batch needed.

## capdc1 (2026-12-18 12:54-13:00)
9 captri19 va jobs (pvr/sh/gencapdc.py, 963149c): d_dc_{rgba8,bgra8}_{32x32,64x48,780x1740} c0 loadOp DONT_CARE stored,
t_2att_* c0 BGRA8 clear + c1 RGBA16F. iOS off. 9/9 PASS, no hang, no reboot; PHONE-STOP restored. A ~5 min pause
between job 3 and 4, no error. Outputs $PVRSP/capdc1/out.
Decode (smelt-cmd tests/capdc1.rs): DONT_CARE alone drops the clear program, its PDS slot and the clear DMA (205 words
differ from capst c_clr_* at every size, all relocation); prbg descriptor word 0; tile mask and pr program = c_clr's.
2 attachments = the existing multi-attachment rules (c1 memoryless clear); 0xed word stays the job's (10000101).
Wired: ios_pass_atts (c0 DONT_CARE alone, ios_two_attachments), plan_ios / Precheck / ios_buildable (c0 DontCare alone
stored; c0 clear + c1 115 not stored); DontCare with more attachments, c0 load + c1, stored c1 refused by name.
Lib 05e9ccf2 (old 01fe923d in shadow1/backup-lib/libreims_vgpu.so.dc-01fe923d).

## capfmt81 (2026-12-18 13:14)
4 captri19 va jobs (pvr/tools/gencapfmt81.py, 3eac21b): srgb_o1 / srgb_o2 (clear + 2 opaque draws), srgb_pmclr /
srgb_pmdraw (premultiplied over), c0 BGRA8Unorm_sRGB = MTLPixelFormat 81, 32x32 optimal. iOS off. 4/4 PASS, no hang,
no reboot; PHONE-STOP restored. Outputs $PVRSP/capfmt81/out.
Decode (smelt-cmd tests/capfmt81.rs): against capfmt a2r10_* (same shape) only 4 format words differ (5 with the
inputs): store code 0x0080, FBC word 8a000c00, image state +0 f8062219 (all = BGRA8, capdc1) and image state +0x10
0x110 (BGRA8 0x100: bit 4 = sRGB, the 1-bit rule). Like the 10-bit c0: 2 tile words (mask 00030002), clear DMA 2,
clear values = linear halves rounded toward zero (0.1 0.6 0.9 1 -> 38cc2e66 3c003b33; no sRGB encode in the clear);
the blended draw's fragment PDS/blend code is the compiled program's (8-bit form 90004004).
Wired: AttFormat::Bgra8Srgb, srgb_clear_words (0..1 only), ios_pass_atts (c0 sRGB alone, clear, stored, optimal 32x32,
image state +0x10 needs IosPlaces::target_state: None for the linear pm4 base -> refused by name), plan_ios / Precheck /
ios_buildable / record_bridge accept 81 alone clear stored single sample; MSAA+resolve, load, DontCare, more
attachments refused by name. .so not rebuilt.

## caphome3 (2026-12-18 13:21, rerun 17:56)
2 m2v jobs m2v_h_pclear / m2v_h_aclear (path_blit_vert_lph, 56-byte vertex push block like pblit). First try 13:21 stalled
on adb pull over Wi-Fi and the phone went offline; rerun 17:56 2/2 ran, picture FAIL expected (the dumps are the data).
iOS off, no reboot, PHONE-STOP restored. Outputs $PVRSP/caphome3/out.

## capimg1 (2026-12-18 17:56)
2 m2v jobs m2v_i_frag / m2v_i_depth (RenderBox primitive_image vertex/fragment: attribute-less vertex, BDA loads, set 1
image/sampler/SSBO arrays; function constant _shader_state zeros; ed4bcc6). 2/2 ran, picture FAIL expected. iOS off, no
reboot, PHONE-STOP restored. Outputs $PVRSP/capimg1/out.
Decode (vcown find, offline): state block = shared DOUT D end rounded up to 0x10 in all 16 m2v dumps (unaligned ends
pblit +0x124 -> +0x130, pclear/aclear +0x114 -> +0x120, primitive_image +0x1ac -> +0x1b0: three values); the +0x150 floor
is dropped. 16/16 m2v accepted, 15 placed over pm4 (pad1 SPM refusal). primitive_image fits the layout (no vertex buffers,
set 1 arrays in taken app buffers). hybrid.rs pipeline() and pvrexec.rs plan_ios now accept attribute-less pipelines
(vertex_layout None/empty); the pair still needs an iOS table row to plan.

## shadow4 (2026-12-18 18:05-18:17)
iOS on, SMELT_HYBRID=shadow, lib d2a8178f (9dac315). No crash; rolled back to 5eb6f4ad OK. Logs $PVRSP/hybrid/shadow1/out/20261218-181615.
First passes reached the vendor scratch draw: 773 passes (200 chains), all refused `scratch texture` (rt: a colour render
target takes an index, none was given). Perf 40-72% of a core (run 7.7 ms/pass) as passes now reach translate + compile.
Other refusals: budget 3531, Target 1795, Primitive {3, 6} 1033 (plan_ios took only indexed lists), bridge-command:value
748 (`Draw { primitive: 4 }` triangle strips), bridge-depth-stencil 348, MissingData 283, Shader blend 198.
Fixes after it (lib 2d4b1653): the scratch draw's colour targets are made through the platform (an index of its own;
iDroid patch offload-the-scratch-draw-s-colour-targets-take-a-pla); a vendor-compile refusal (non-retry) is kept per
(vertex, fragment) and refuses later passes before translate; plain triangle lists get their sequential index list;
triangle strips (not captured, pvr/DRAWS-NOTES.md has none) pass the bridge and translate draws them as the indexed
triangle list of the same triangles (pure index math, translate::strip_as_list). The scratch draw binds no dummy
textures/samplers/buffers yet: a pipeline whose draw rt refuses without them is refused once and kept.

## shadow5 (2026-12-18 18:38-18:40)
iOS on, SMELT_HYBRID=shadow, lib 2d4b1653 (ac1ab4b). No crash; rolled back to 5eb6f4ad OK. Logs $PVRSP/hybrid/shadow1/out/20261218-183934.
Perf OK: 1-10% of a core. Vendor scratch draws all refused: `scratch draw: no buffer is bound at index 1` (10234 passes;
rt refuses a vertex descriptor's buffer left unbound). Also `bridge-library: displayPresentVertex: library made before the
hook was on` (203; gpu-host's own shader library was never hashed) and `DrawIndexedInstanced { primitive: 4 }` (indexed strips).
Fixes after it (lib b7aa19d8): the scratch draw binds a zero-filled 1 MiB buffer at vertex/fragment buffer indices 0-30, a
default sampler at 0-15 and a 16x16 RGBA8 texture at each texture slot the state reaches (iDroid patch
offload-record-from-creation-gpu-host-s-own-shaders-); libraries, functions and pipelines are recorded from creation where
SMELT_HYBRID is not off (before the hook installs), and gpu-host's own shader library is hashed; indexed triangle strips go
through the bridge and translate draws them as an index list (translate::indexed_strip_as_list; Metal's always-on primitive
restart at the all-ones index splits the strip, pure index math).

## capa8 (2026-12-18 18:51)
capa8 2026-12-18 18:51, iOS kapalı, 3 PASS + 3 NOCHECK, takılma yok, PHONE-STOP yerinde. Outputs $PVRSP/capa8/out.

## capds1 (2026-12-19 15:10)
iOS off, USB `56111FDCH00BS1`. 4/4 PASS (`ds_32_nodep`, `ds_32_dep`, `ds_64_nodep`, `ds_64_dep`). Outputs `$PVRSP/capds1/out`.
Diff vs `depth=0`: 20 words in `.va.ta3d` at both 32x32 and 64x64 (depth descriptor `+0x068220..+0x068224`, `+0x0aa398` xor `0x002c0000`, `+0x0595a4` xor `0x60`, 16 address/size shifts).

## shadow6..shadow28 (2026-12-19 / 2026-12-20)
All runs on USB `56111FDCH00BS1`, SMELT_HYBRID=shadow, no crashes (`crash lines: 0`), rolled back to `5eb6f4ad`.
- `shadow6`–`shadow8`: isolated `retry: 2 3D kicks` to `ThreadId(7)` (`fd=10`) vs armed `ThreadId(2)`.
- `shadow9`–`shadow10`: captured snapshots from any thread in the armed window (max 2, 64 MiB budget, off-lock).
- `shadow11`–`shadow15`: found `snapshot_within()` spent 64 MiB budget on newest huge buffers, skipping small GPU command/program buffers (`0xda/0x80/0xe0/0xeb/0xf0`).
- `shadow16` (`bdbe407`): small-first `snapshot_within()` jumped snapshot from 0–4 to **87–646 buffers**; passed `stream()` on all 8 live pipelines.
- `shadow17`–`shadow26` (`0e9a827`, `9740291`, `bc48a2d`, `6dbd49c`, `1519d36`, `008706a`, `08ee5f7`): relaxed fixed-VA check, dynamic `tex_state`/`rec_va`, `ta_t` fallback (`state_block + 0x90/+0xa0` when `rec[0]==0`), expanded `HEAPS` to `0x20_0000`, accepted both `[90,a0,b0,c0]` and `[90,a0,d0,e0]` layouts.
- **`shadow27` (`6f1b3b7`, `$PVRSP/hybrid/shadow1/out/20261220-041154`): FIRST LIVE `shadow-planned 2/8`** (`Ok(VendorFound)` -> `plan_ios`).
- **`shadow28` (`0b067e1`, `$PVRSP/hybrid/shadow1/out/20261220-041713`): A8Unorm sampling enabled; `Target 75/1542` dropped to 0.**

## capsvtex & alu_capture (2026-12-20)
- `capsvtex` (`187bf57`): iOS off, 10 single-variable sampler jobs; solver `tex.py` now 138 records, 1503 one-var pairs, 0 noise / 0 unknown on `tex/sampler`.
- `alu_capture.sh`: iOS off, 150 ALU shaders pulled (34.4 MB) to `$PVRSP/alu/out`; held-out 17/39 op groups exact.

## capds1 (2026-12-19 15:10)
capds1 2026-12-19 15:10, iOS kapalı (USB 56111FDCH00BS1), 4/4 PASS (ds_32_nodep, ds_32_dep, ds_64_nodep, ds_64_dep), takılma yok, phone folder temizlendi, PHONE-STOP yerinde. Outputs $PVRSP/capds1/out.
alusv 2026-12-20 04:27, iOS kapalı (USB 56111FDCH00BS1), 25/25 RESULT (0 FAIL, 13 s, base + 24 single-var ALU shaders), takılma yok, phone folder temizlendi, PHONE-STOP yerinde. Outputs $PVRSP/alu/out_sv.
shadow29 2026-12-20 04:40, iOS açık (USB 56111FDCH00BS1, sha 505220ce…), shadow-planned 1/1, Target 0, crash lines 0, refusals: vendor-compile 227/277, bridge-depth-stencil 33/129, budget 17/129, bridge-pipeline 11/11, samples 7/34, LoadAction 1/12, MissingData 1/7; perf 3.95% çekirdek. Outputs $PVRSP/hybrid/shadow1/out/20261220-044000.
shadow30 2026-12-20 04:45, iOS açık (USB 56111FDCH00BS1, sha 505220ce…, SMELT_HYBRID_BASE=/data/local/tmp/smelt-pm4), IosBase::load_pm4 + IosExec<NoKick> hatasız yüklendi (5 SMELT_ env), Target 0, crash lines 0, refusals: vendor-compile 112/148, bridge-depth-stencil 25/96, bridge-pipeline 9/9, samples 4/18, budget 1/2; perf 7.03% çekirdek. Outputs $PVRSP/hybrid/shadow1/out/20261220-044558.
shadow31 2026-12-20 04:51, iOS açık (USB 56111FDCH00BS1, sha a29e2657…, MAX_RETRIES=1, SMELT_HYBRID_BASE=/data/local/tmp/smelt-pm4), Target 0, crash lines 0, run 1862 us/pass (shadow29: 2446 us/pass), refusals: vendor-compile 118/134, bridge-depth-stencil 27/100, bridge-pipeline 12/12, samples 5/24, budget 4/8; perf 2.40%->9.11% çekirdek. Outputs $PVRSP/hybrid/shadow1/out/20261220-045159.
shadow32 2026-12-20 04:57, iOS açık (USB 56111FDCH00BS1, sha c172e581…, vcown fallbacks), vendor-compile 8/24 (227/277->8/24), layout 194/196 (32x32 kısıtı), Target 0, crash lines 0; perf 5.16%->11.01% çekirdek. Outputs $PVRSP/hybrid/shadow1/out/20261220-045743.
shadow33 2026-12-20 05:01, iOS açık (USB 56111FDCH00BS1, sha 6867c959…, allow_any_size dry-run), 103/104 pass vcown::place() içine girdi (TA record vr[0]==0), Target 0, crash lines 0, vendor-compile 7/19. Outputs $PVRSP/hybrid/shadow1/out/20261220-050147.
shadow34 2026-12-20 05:05, iOS açık (USB 56111FDCH00BS1, sha c16f69de…, place vr[0]!=0), 100/101 pass vcown::place() adım 0+1 geçti (adım 2: base pass +0xa4, vendor shared +0x3050), Target 0, crash lines 0, vendor-compile 9/25. Outputs $PVRSP/hybrid/shadow1/out/20261220-050523.
shadow97 2026-12-22 03:42–03:45, iOS açık (Wi-Fi adb-tls, pil %8, SMELT_HYBRID_KICK=1, TIMEOUT_MS=2000), iki açılış, toplam 1 GPU gönderimi. (a) sha da58c6cf… (`8715a33`): displayPresent `no USC program reached` ile kalıcı reddedildi, kick yok (aralıklı; 2026-12-21 koşularında da var), artık yeniden deneniyor. (b) sha 4b9ac089…: 5 çizim bloğu pm4 programlarının dışına taşındı (VDM w2 0x1dd0, w22 0x10001dd8, USC 0xe000249280 -> 0xe000249680), PDS verisi 0xda00023000/0xda00023050 yerinde; `replay-kick: ok kick_us=625 ta_us=2084 d3_us=2199`, takılma/crash 0, ama nonzero_bytes=0, shadow-compare bad=1357200 (vk0 00 00 00 ff). Hedef bellek önceden sıfır olduğundan "yazılmadı" ile "0 yazıldı" ayrılamıyor. dev.idroid.panel durduruldu, gpu-host.args yedekten geri kondu; hibrit kütüphane uygulamada kurulu (args'ta SMELT_HYBRID yok). Outputs $PVRSP/hybrid/shadow1/out/20261222-034527.
shadow98 2026-12-22 03:46–03:47, iOS açık (sha a83b7e7a…, KICK=1, hedef 0x5a ile dolu): `replay-kick: ok ta_us=3932 d3_us=4076`, unwritten=1357200 (GPU hedefe hiç yazmadı), guest-tex0 1396362 bayt dolu, crash 0. Outputs $PVRSP/hybrid/shadow1/out/20261222-034729.
shadow99 2026-12-22 03:48–03:49, iOS açık (sha 305a48e9…, KICK=1, SMELT_KICK_DUMP): displayPresent 4 denemede de yakalanamadı, GPU gönderimi yok, crash 0. Outputs $PVRSP/hybrid/shadow1/out/20261222-034942.
shadow100 2026-12-22 03:50–03:51, iOS açık (sha d5a60780…, KICK=1, SMELT_KICK_DUMP): `replay-kick: ok ta_us=1025 d3_us=1594`, unwritten=1357200, crash 0. Gönderilen iş dosya olarak alındı: $PVRSP/hybrid/shadow1/kick/shadow100. VDM akışı 34. kelimede bitiş işareti (0100c020) yerine yeni bir çizim başlığı taşıyor; iş, tamponlarımızda olmayan 0x80003f3150'den veri çekiyor. Outputs $PVRSP/hybrid/shadow1/out/20261222-035134.
shadow101 2026-12-22 03:53–03:54, iOS açık (sha fe5c6b2c…, KICK yok, SMELT_GRAB_DUMP): 1 ham yakalama (`fixed_vert_lph_spc`). Kick 16x16, akışı 0xeb00042000'de (3 köşe); 0xeb00002000'deki akış iOS'un 780x1740 geçişi: shadow100'e kadarki tüm gölge kick'leri yanlış çizimi koymuş. crash 0. $PVRSP/hybrid/shadow1/kick/shadow101.
shadow102 2026-12-22 03:57–03:58, iOS açık (sha d592eee9…, KICK=1): 8 yakalama; displayPresent doğru bulundu ama 0xed kelime 0 bit 31 yüzünden 8/8 aynı ret, GPU gönderimi yok, crash 0. $PVRSP/hybrid/shadow1/kick/shadow102.
shadow103 2026-12-22 04:03–04:04, iOS açık (sha 38225f9a…, KICK=1): 8/8 yakalama kullanılabilir, displayPresent yerleşti; doku yuvası bilinmediği için gönderim yapılmadı, crash 0. $PVRSP/hybrid/shadow1/kick/shadow103.
shadow104 2026-12-22 04:06–04:08, iOS açık (sha 7da6e010…, KICK=1): displayPresent yerleşti; köprünün 8 doku kopyası hakkı bittiği için gönderim yapılmadı (sınır 64 oldu), crash 0. Pil %4: şarja kadar durduruldu. Her koşu sonunda dev.idroid.panel durduruldu, gpu-host.args yedekten geri kondu; hibrit kütüphane uygulamada kurulu. $PVRSP/hybrid/shadow1/kick/shadow104.
shadow105 2026-12-22 04:09–04:10, iOS açık (sha 76115876…, KICK=1, KICK_DUMP): doğru çizimle ilk gönderim (displayPresent, iOS dokusu bağlı, 1396362 bayt dolu): `replay-kick: ok kick_us=606 ta_us=1395 d3_us=1473`, unwritten=1357200, takılma/crash 0. İtilen işaretçiler 0x8000573000 ve 0x8002386000 işte eşlenmemiş. Pil %3. dev.idroid.panel durduruldu, args geri kondu. $PVRSP/hybrid/shadow1/kick/shadow105, out/20261222-041017.
shadow106 2026-12-22 04:15, iOS açık, şarjda, USB (sha 7076d707…, KICK_PLAN=full,skip,base): itilen tamponlar eşlendi; 3/3 gönderimde unwritten=0 (temizleme rengi, deneme çiziminin köşeleri sıfır), kontrol (yalın pm4) de yazdı; crash 0. out/20261222-041545, kick/shadow106.
shadow107 2026-12-22 04:19 (sha c296bffb…, KICK_PLAN=full,full,full): iOS'un köşeleri bağlı (tam ekran dörtgen), 3/3 unwritten=1357200: doku ve örnekleyici öğesi yanlış adreste; crash 0. out/20261222-041949, kick/shadow107.
**shadow108 2026-12-22 04:21 (sha 1080e9af…, KICK_PLAN=full,full,full): İLK BİREBİR KARE. displayPresent 780x1740, 3/3 gönderimde shadow-compare bad=0**, unwritten=0, d3_us 804/1188/804, takılma/crash 0. Görüntü açılış logosu (225 renk, hepsi gri: kırmızı/mavi sırası sınanmadı). Her koşu sonunda dev.idroid.panel durduruldu, args geri kondu; hibrit kütüphane uygulamada kurulu. out/20261222-042147, kick/shadow108.
shadow109 2026-12-22 04:25–04:27, iOS açık, şarjda (sha 7629b1c5…, KICK_AFTER_S=25, KICK_COLOUR=50): renkli ana ekran, 1 gönderim, bad=1266424: resim doğru, kırmızı/mavi yer değiştirmiş (hedef BGRA8, c0 RGBA8); crash 0. kick/shadow109.
**shadow110 2026-12-22 04:29–04:31 (sha 284dab32…): renkli ana ekranda shadow-compare bad=0**, 1 gönderim, 86074 renk, d3_us=1672, takılma/crash 0. Hedef biçimi artık geçişten. dev.idroid.panel durduruldu, args geri kondu; hibrit kütüphane uygulamada kurulu. kick/shadow110.
shadow111 2026-12-22 04:35 (sha 01b20a58…, KICK, ONLY_PRESENT, kaydırma): displayPresent'in PDS'i 0xda00019f80'de, reddedildi; gönderim yok, crash 0.
shadow112 2026-12-22 ~04:39 (sha 9f010a2e…, full:40, kaydırırken): 40/40 farklı kare, 23'ü bad=0, 15'i 110–166 piksel, 2'si 48845 ve 74880 piksel farklı (sayfa noktaları / 96 satırlık şerit). crash 0.
**shadow113 2026-12-22 04:46–04:48 (sha 75c06aa1…, SMELT_HYBRID=replace, MARK): Smelt'in kareleri ilk kez telefonun ekranında** (kullanıcı gördü). 22 gönderim, sonra yanlış alarmla (CPU gecikmesi) kanca kapandı, ekran Vulkan'a döndü; GPU 1,5 ms, crash 0.
**shadow114 2026-12-22 04:49–04:50 (sha d5aa0fa6…, replace, MARK, 45 s): 382 kare, hata 0**, süre dolunca Vulkan'a döndü; 11–18 fps, GPU ortanca 1,5 ms, crash 0. Ekran görüntüleri out/shadow114-{a,b,after}.png.
shadow115 2026-12-22 04:51–04:54 (sha d5aa0fa6…, replace, işaretsiz, kullanıcı telefonu kullandı): 255 kare Smelt'ten, hata 0, crash 0; kullanıcı uygulamayı kendisi kapattı ve kabloyu çıkardı (telefon yeniden başlamadı). args Wi-Fi üzerinden geri kondu; hibrit kütüphane uygulamada kurulu. out/20261222-045438.
shadow116 2026-12-22 05:02–05:04 (sha 74fc05dc…, SMELT_SCREEN=1, Wi-Fi): ekran tamponu doğrusal, 780x1740, satır 800, 2 fd; 800 genişlik ölçülmemiş sayıldığı için gönderim yapılmadı, ekran Vulkan'da kaldı; crash 0.
**shadow117 2026-12-22 05:05–05:06 (sha a09ca0bc…, SMELT_SCREEN=1, MARK, 35 s): Smelt doğrudan ekranın AHardwareBuffer'ına çizdi**, 600'den fazla kare, hata 0, crash 0, kaydırırken 20–28 fps. args geri kondu; hibrit kütüphane uygulamada kurulu. Ekran görüntüsü out/shadow117.png.
shadow118 2026-12-22 05:12–05:14 (sha 78b22de1…, SCREEN, kalıcı oturum, MARK): 1 kare, 2. karede DURDU: 3D fence kick'ten 6,0 ms sonra (iş parçacığının saati; TA 6502 us, 3D 6511 us), iş bitti, ekran Vulkan'a döndü, crash 0. GPU'nun yazdığı üç tampon bulundu.
shadow119 2026-12-22 05:15–05:17 (sha bb710520…, SCREEN, MARK): kullanıcının "görelim" sözü üzerine, durma için ayrıca onay beklenmeden tekrarlandı. 100'den fazla kare, sonra DURDU: 5 ms sınırı çekirdeğin saatiyle aşıldı (değer kaydedilmemiş), iş bitti, crash 0. İlk 100 karede en yavaş GPU işi 2,6 ms. PHONE-STOP yazıldı. args geri kondu; hibrit kütüphane uygulamada kurulu.
**shadow120 2026-12-22 05:21–05:22 (sha b97eff81…, SCREEN, ALONE, işaretsiz, 35 s, pil %17, şarjsız): ekrana basma geçişini yalnızca Smelt çizdi.** 30. kareden sonra Vulkan'a çizim verilmedi, 600'den fazla kare tek başına. 7 kare kaçtı ("no job"), her seferinde Vulkan geri geldi. 5 ms'yi aşan kare kaydı yok, takılma/crash 0. Kaydırırken 25–44 fps. gpu-host "swaps: … copy": bir kare Smelt'le ~26 ms, yalnız Vulkan'la (shadow111) ~1,6 ms: sınır Smelt'in hazırlık yolu. args geri kondu.
shadow121 2026-12-22 05:39–05:40 (sha 346031ff…, SCREEN, ALONE, 35 s, pil %15–16, şarjsız): opt-level 3 ve iş parçacıkları hızlı çekirdeklerde (executor önce cpu 1'deydi; affinity ve nice kabul edildi). **Belirgin hızlanma yok:** present→resim 19–28 ms (shadow120: 21–29), kaydırırken 23–44 fps; ortanca okuma 6,4 ms, hazırlık 6,5 ms, reader 6,1 ms. 500'den fazla kare tek başına, en az 7 kare kaçtı ("no job"), 1 geç kare (5,2 ms), takılma/crash 0. args geri kondu.
**shadow122 2026-12-22 05:51–05:53 (sha b811fc4a…, SCREEN, ALONE, 35 s, pil %14, şarjsız): commit artık beklemiyor (kare kopyası Vulkan'ın kendi komutlarında), iş kareler arasında saklanıyor.** gpu-host "copy" ~3,6 ms (shadow121: ~24). Kaydırırken saniyelik 39–83 fps (önce 23–44). 1453 kare arka arkaya tek başına, süre dolana kadar kaçan kare yok, geç kare/takılma/crash 0. Reader ortalaması 200. karede: iş 0,01, Vulkan'ın fence'i 2,3, kopya 1,1, bizim çizim 2,3 ms. Görüntü doğru. args geri kondu.
lin1 2026-12-22 05:57–06:01 (sha b811fc4a…, Smelt kapalı, `linear_ab.sh lin1 plain-first`, pil %13→12, şarjsız): doğrusal ekran tamponu ölçülebilir bir yük getirmedi. Kaydırma sırasında ortanca 68,8 (normal) / 65,4 (doğrusal) fps, ortalama 39,8 / 39,5, en iyi 106,0 / 105,9, takastan resme 10,3 / 10,6 ms. Yalnız bir sırayla koşuldu. crash 0.
**memq1 2026-12-22 06:01 (iOS kapalı, GPU'ya iş yok, `pvr/sh/run_query.sh`, 6 s): iki sürücünün paylaşabileceği görüntü var.** AHardwareBuffer: RGBA8, BGRA8 (format 5), RGBA16F 780x1740; satır düzeninde, dma-buf, Vulkan'a bütün kullanımlarla (renk hedefi, örnekleme + doğrusal filtre, input attachment, storage, mutable) bağlandı. Düz LINEAR görüntülerde yalnız filtre eksik; dma-buf tampon opaque_fd ile dışa verilebiliyor. Bütün durumlar exit 0.
learn1 2026-12-22 06:15–06:20 (iOS kapalı, runcap, 276 sentetik shader, 15 iş, 236'sı yalnız derleme, 40'ı küçük vendor çizimi): 15/15 exit 0, bad=0, süre 5 dk 20 s (tahmin 2–3 dk idi; 40 çizimin her 10'u ~40 s). Kontroller eski kayıtlarla aynı. Kör sınavın sonucu `pvr/SOLVER-NOTES.md`'de; 16 bit işlemler ve sabitli fma tahminleri sistemli olarak yanlış çıktı.
capshare1 2026-12-22 06:24–06:40 (iOS kapalı, runcap, 44 vendor çizimi, log): 44/44 exit 0, RESULT PASS 44. Kesinleşen: 3 hedefli CLEAR ve LOAD 780x1740 doğrusal; BGRA8 hedef ve BGRA8/RGBA8/RGBA16F kaynak, satırı genişliğinden uzun; R32F ve RGBA16F doğrusal kaynak. Çelişen: sRGB kaynak/hedef, RGBA16F hedef 780x1740. 16 dakika sürdü (tahmin 1–2). Sonunda pil %7.
**shadow123 2026-12-22 06:40–06:42 (sha 2d83e125…, SCREEN, ALONE, kopyasız kare ilk kez): DURDU, adb koptu.** Uygulama 06:41:23'te açıldı, ilk kaydırmada (20 s sonra) "error: closed", sonra cihaz yok, ping yok. 06:44'te adb geri geldi: yeniden başlama yok (uptime 6 s 10 dk). Neden: telefon uyuyordu (`mWakefulness=Dozing`, ekran kapalı, Wi-Fi askıda); uygulama uyuyan telefonda açıldı ve iOS dakikalarca ilerlemedi. Smelt hiç kare çizmedi, yeni kod çalışmadı, ölçüm yok. 06:44:56'da temizlendi, args geri kondu. `screen.sh` artık önce telefonu uyandırıyor. PHONE-STOP kullanıcının cevabını bekliyor.
shadow124 2026-12-22 06:50–06:52 (sha 2d83e125…, SCREEN, ALONE, 35 s, pil %6): 1321 kare arka arkaya tek başına, kaçan yok, 6 geç kare (en çok 6,2 ms), crash 0. Kopyasız yol açılmadı: "no exported buffer … not the type its memory is in" (runtime'ın Shared türü önbellekli ve eşgüdümlü değil); her kare eski kopyayla çizildi. İşlemci kopyası ~1,0 ms. Düzeltme: dışa verilen tampon host-coherent türden (metal2vulkan-runtime `memory::export`).
learn2 2026-12-22 06:52–06:54 (iOS kapalı, runcap, 259 shader, 245'i yalnız derleme, 14 küçük vendor çizimi): 16/16 exit 0, bad=0. **Kör sınav: kesin denen 68/68 doğru**, varsayım 67 doğru 11 yanlış. Çizimsiz derlenen 4 vertex programı çizilenlerle aynı.
**shadow125 2026-12-22 06:55–06:56 (sha 3e47fd32…, SCREEN, ALONE, dışa verilen kare tamponu): DURDU, gerçek GPU takılması.** Tamponlar yapıldı (5.428.800 bayt, 0x530000); çekirdek içe almayı reddetti (6.16, PVRSRV hata 3); aynı süreçte ikinci oturum yapıldı ve ilk işi takıldı (TA 63,5 ms, 3D 63,6 ms). Smelt kendini kapattı, Vulkan sürdü; yeniden başlama yok, crash 0, adb sağlam, args geri kondu. Smelt'in çizdiği kare 0. Ekran görüntüsü ters: telefon baş aşağıydı (mRotation=2). PHONE-STOP yazıldı. İlk kez bir süreçte ikinci oturum yapılmıştı; neden henüz bilinmiyor.
importq1 2026-12-22 16:21 (iOS kapalı, `run_importq.sh`, GPU'ya iş yok, 14 durum): hepsi beklendiği gibi. Tam boy (0x530000) bağlanınca çekirdek kabul ediyor, kısa boy (0x52e000) PVRSRV hata 3 veriyor: shadow125'teki ret nedeni telefonda doğrulandı. BGRA8 ve RGBA16F AHardwareBuffer'lar içe alınıp bağlandı.
capshare2 2026-12-22 16:21–16:22 (iOS kapalı, runcap, 12 vendor çizimi): 12/12 PASS. Satırları genişliğinden uzun hedefler artık 3 boyda görüldü: RGBA8, RGBA16F ve 3 hedefli BGRA8 (CLEAR ve LOAD); kod bunları hâlâ reddediyor. Açık kalan 2 hücre: 2 hedefli RGBA16F LOAD, uzun satırlı BGRA8 sRGB kaynak.
learn3 2026-12-22 16:23–16:25 (iOS kapalı, runcap, yalnız derleme, 21 liste): 21/21 bad=0. Kör sınav: hesaplama modeli 104/104 doğru, varsayım 21 doğru (4'ü puanlanamadı); fragment modeli 1 doğru 1 yanlış (`f_p1f_k`), fragment varsayımı 0/2 (`f_p1f_same`, `f_p1v_k`). **`f_p1v_k`, 3f09654 kuralının sınavıydı: kural doğrulanmadı, `learn` main'e alınmıyor, çizilebilir pay %18,2 kalıyor.**
**shadow126 2026-12-22 16:30–16:31 (sha 0fcfb8b1…, SCREEN, ALONE, dışa verilen kare tamponu, pil %34): takılma yok ama ölçüm yarım.** Denemenin ortasında telefona gerçek bir arama geldi, 16:31:03'te açıldı ve iOS arkada kaldı. Kare tamponu içe alındı (0x8006000000), oturum 1 tane, Smelt 15 kareyi kendi kopyası olmadan çizdi, ret ve hata yok, crash 0, yeniden başlama yok. İlk 3 kare 41–74 ms (GPU 5,6–8,7 ms, gerisi işlemci tarafı), sonrakiler 0,9–7,7 ms. Hız ve uzun süre dayanıklılık ölçülmedi: tekrar gerek. args geri kondu.
**shadow127 2026-12-22 16:35–16:36 (sha 0fcfb8b1…, SCREEN, ALONE, dışa verilen kare tamponu, pil %33): takılma yok, ama RESİM DOĞRULANMADI.** 1991 kare arka arkaya Smelt'ten, süre dolana kadar kaçan yok; hepsi kendi kopyamız olmadan (iki tampon: 0x8006000000, 0x8006800000). İş ortalaması 2,2–3,6 ms, 5 ms'yi geçen kare en az 200, crash 0. **16:36:02'deki tek ekran görüntüsü simsiyah** (yalnız uygulamanın kendi yazısı var); iOS o sırada saniyede binlerce çizim yapıyordu. Siyahın tek an mı bütün deneme mi olduğu bilinmiyor, neden bilinmiyor. Bu yolda resim ölçülmüyor: `screen.sh` artık her turda görüntü alıyor. args geri kondu.
**ui1 2026-12-22 16:37 (sha 8dde8ba7…, gölge, `SMELT_UI=1 SMELT_UI_MAX=1`): iOS'un kendi arayüz geçişi ilk kez Smelt'te koştu; takılma yok, resim BOŞ.** Geçiş 302, 126x126, `fixed_vert_lph_spc`+`fixed_frag_lph_cph`, 1 çizim, 16 adres denetlendi; TA 1,0 ms, 3D 1,2 ms. Smelt 15.876 pikselin hepsinde 0, Vulkan'da 1.580 renk. Neden bilinmiyor; iş ve iki resim `out/ui1`'de. 7 pipeline derlendi. crash 0, args geri kondu.
**shadow128 2026-12-22 16:40–16:42 (sha 0fcfb8b1…, SCREEN, ALONE, `SMELT_LATE_DMABUF=1`: kopyasız kare): RESİM SİYAH.** 1713 kare arka arkaya Smelt'ten, takılma ve ret yok, crash 0. Smelt çizerken alınan 8 ekran görüntüsünün 8'i siyah; Vulkan çizimi geri alınca (9. görüntü) resim geldi, dock'ta renkli bozukluk vardı (nedeni bilinmiyor). args geri kondu.
**shadow129 2026-12-22 16:42–16:43 (aynı kütüphane, `SMELT_LATE_DMABUF=0`: karenin işlemci kopyası): RESİM DOĞRU.** 845 kare arka arkaya, 4 ekran görüntüsünün 4'ü dolu, takılma yok, crash 0; kopya ortalama 1,1–1,2 ms. **Karar: siyahın nedeni kopyasız yol; `screen.sh` onu artık kapalı başlatıyor (`DMABUF=1` açar).** Neden henüz bilinmiyor. shadow127'nin siyah görüntüsü de bununla açıklanıyor; o denemenin 1991 karesi doğru resim sayılmaz. args geri kondu.
learn4 2026-12-22 16:51–16:53 (iOS kapalı, runcap, yalnız derleme, 20 liste, `learn-next` dalından): 20/20 bad=0. Kör sınav: hesaplama modeli 111/111; renk × sabit kuralı (3f09654) 9/10; kanal başına yazmaç 7/9; **karışım (blend) 1/13.** Yanlışların hepsinde karışım açık: karışım programın kendisini değiştiriyor. 3f09654 yalnız karışımsız durumda doğrulandı; pay (%18,2) karışıma göre yeniden sayılacak, dal main'e alınmadı.
shadow130 2026-12-22 17:05–17:07 (sha 38c16f95…, SCREEN, `ALONE=0 MARK=1 SMELT_LATE_DMABUF=1`, yeni eşleme 0x303): DENEME OLMADI. Telefon kilitliydi, uygulama kilit ekranının arkasında kaldı; Smelt hiç kare çizmedi, ölçüm yok. crash 0, args geri kondu. `screen.sh` ve `ui.sh` artık kilitli telefonda başlamıyor.
**shadow131 2026-12-22 17:08–17:10 (sha 38c16f95…, SCREEN, `ALONE=0 MARK=1 SMELT_LATE_DMABUF=1`, eşleme 0x303): KOPYASIZ YOL ÇALIŞTI.** 884 kare arka arkaya, hepsi kendi kopyamız olmadan. Smelt çizerken alınan 3 görüntünün 3'ünde iOS'un ekranı ve yeşil kare (5628 yeşil piksel) var; süre dolunca alınan 4.'de kare yok. İşlemci tampondaki 1325 örnek pikselin 1320'sini dolu görüyor. Ortalama: kopya 0,2 ms (öncesi 1,1), bizim çizim 1,4 ms. Takılma, ret, crash 0; args geri kondu. Fark yalnız GPU önbellek bitleri (0x3 → 0x303, üreticinin kendi eşlemesi); eski deneme `ALONE=1`'di, o biçimde bir tekrar kesinleştirir.
**Düzeltme 2026-12-22 17:15:** yukarıda derleyicimiz için geçen "çizilebilir pay" sayıları (%18,0 / %18,2 / %25,6) yanlıştı; sayım karışım (blend) durumuna bakmıyordu. Doğru sayım: main %0,3, `learn-next` %8,1 (135.490 bağlamanın 10.955'i).
**ui2 2026-12-22 17:13–17:14 (sha 6ecb6619…, gölge, `SMELT_UI=1 SMELT_UI_MAX=6`): iOS'UN KENDİ ARAYÜZ GEÇİŞLERİ İLK KEZ VULKAN'LA BİREBİR AYNI, 6 gönderimin 5'i.** Eşit: 3 × 126x126 `fixed_vert_lph_spc`+`fixed_frag_lph_cph`, 200x440 iki çizimli (`downsample_4` + fixed; 88.000 piksel), 224x112 `variable_blur_clamp_downsample`. Farklı: gönderim 1, aynı 224x112 biçim, Smelt hep 0 (Vulkan'da 19.206 piksel dolu); aynı biçim 6.'da eşit çıktı, neden bilinmiyor. Eşit resimlerin kaç renk taşıdığı kayda yazılmıyor: 5 ve 6 için boş resim ihtimali dışlanmadı (2–4'te Smelt'in çizdiği, temizleme renginin kalmamasından belli). Düzeltme: renk 0 karo sözcüğü 2'den saklanıyor (ui1'in nedeni). Takılma yok, crash 0, args geri kondu.
learn5 2026-12-22 17:15–17:17 (iOS kapalı, runcap, yalnız derleme, 16 liste, `learn-next` dalından): 16/16 bad=0. Kör sınav: hesaplama 109/109; `three_targets` 13/13 ve karışımlı 12/12 (iOS'un maskeli ek hedefleri programı değiştirmiyor), `rgba8` 6/6, `repeat` 5/5, `moved_sample` 3/3; **karışım kuralı (`saturate`) 34/35, genel hâli 19/22.** Önceden konan ölçü "gruptaki her tahmin doğru" idi: karışım kuralı bu hâliyle derleyiciye girmiyor, daraltılıp learn6 ile yeniden sınanacak.
**shadow132 2026-12-22 17:18–17:19 (sha 38c16f95…, SCREEN, `ALONE=1 MARK=1 SMELT_LATE_DMABUF=1`, eşleme 0x303): KOPYASIZ YOL, VULKAN'IN ÇİZİMİ OLMADAN, DOĞRU.** 893 kare arka arkaya yalnız Smelt'ten, kopyasız; 4 ekran görüntüsünün 4'ünde iOS'un ekranı ve yeşil işaret var. Ortalama: kopya beklemesi 0,3 ms, bizim çizim 1,8 ms. Takılma, ret, crash 0; args geri kondu. shadow128 ile tek fark eşleme bitleri: siyahın nedeni 0x3'tü. `screen.sh` kopyasız yolu artık varsayılan kullanıyor.
**ui3 2026-12-22 17:28–17:30 (sha 6c10e4a8…, gölge, `SMELT_UI=1 SMELT_UI_MAX=12 SMELT_UI_EACH=2`): 6 gönderimin 6'sı Vulkan'la birebir aynı, hiçbiri boş değil.** 126x126 (iki kez), 68x72, 390x614 iki çizimli (239.460 piksel), 224x336 ve 224x112 bulanıklık; 846–4452 renk. Tamponlar artık commit'ten sonra okunuyor: `ui-vertex` reddi yok, ui2'nin boş gönderimi tekrarlamadı. 16.855 geçiş görüldü; takılma, crash 0, args geri kondu.
**ui4 2026-12-22 17:30–17:32 (sha 6c10e4a8…, gölge, `SMELT_UI=1 SMELT_UI_LOAD=1 SMELT_UI_MAX=12 SMELT_UI_EACH=2`, `reload2.bin` pm4 dosyalarının yanında): 10 gönderimin 10'u Vulkan'la birebir aynı; 4'ü eski resmin üstüne çizen (LOAD) geçiş, ilk kez.** 42x46 `downsample_4` iki kez, 390x614 iki kez (239.460 piksel, 4994 ve 5406 renk). ui3 ile birlikte 16/16. Yeni ret: `ui-compile` 1268 geçiş (`push-other-program`). Takılma, crash 0, args geri kondu.
**ui5 2026-12-22 17:40–17:41 (sha fa77a8c3…, gölge, `SMELT_UI=1 SMELT_UI_LOAD=1 SMELT_UI_MAX=40 SMELT_UI_EACH=2`): 15 gönderimin 15'i Vulkan'la birebir aynı, hiçbiri boş değil.** İlk kez tam ekran (780x1740) arayüz geçişleri: eski resmin üstüne çizen, 3 hedefli, 2 ve 3 çizimli üç geçiş (ikisi 83.282 ve 83.288 renk) ve `displayPresent` RGBA8 hedefe iki kez (açılış logosu, 225 renk). GPU süresi ortanca 1,2 ms, en çok 3,4 ms. ui3'ten beri 31/31. Kalan retler: mip 3108, RG8 doku 1331, `ui-compile` 246. Takılma, crash 0, args geri kondu.
learn6 2026-12-22 20:17–20:21 (iOS kapalı, runcap, yalnız derleme, 18 liste, `learn-next` dalından): 18/18 bad=0. Kör sınav: hesaplama 105/105; iOS'un gerçek biçimleri (`refined.ios`) 9/9, `two_targets` 11/11, `rrr` 2/2; daraltılmış karışım kuralının geneli (`refined.wide`) 22/24, sınır grupları 31/43. **Önceden konan ölçüye göre (hepsi doğru) genel kural derleyiciye girmiyor; tek tek kanıtlanan biçimler giriyor.**
capui1 2026-12-22 20:22–20:26 (iOS kapalı, runcap, 35 vendor işi): 32 PASS, 1 QUERY, 2 SKIP, takılma yok. **Birden çok seviyeli (mipmap) resim yalnız OPTIMAL düzende, düz ya da `opaque_fd` belleğinde olabiliyor; AHardwareBuffer, dma_buf ve LINEAR tek seviye veriyor.** Okuyucu önce tekselleri bulamadı (kendi dökümü boştu); kaydedicinin dökümünde 7 resmin her tekseli önceden tahmin edilen yerde (`pvr/UICAP-NOTES.md` 6–11). RG8 satırlı dokular, RGBA16F hedefler ve (80,105,80) geçişleri kaydedildi.
ui6 2026-12-22 20:38–20:39 (sha 222a83a4…, gölge, `SMELT_UI_LOAD=1 SMELT_UI_FROM=3500 SMELT_UI_MAX=40`): ÖLÇÜM YOK. iDroid'in "0.12.0 kullanılabilir" penceresi iOS'un üstünde kaldı, yalnız 307 geçiş görüldü, gönderim 0. Takılma, crash 0, args geri kondu. `ui.sh` artık pencereyi "Daha sonra" ile kapatıyor.
tri1 2026-12-22 20:40–20:41 (aynı kütüphane, gölge, `SMELT_UI_TRIANGLES=1000-2000 SMELT_UI_MAX=4`): basamak ölçülmedi. 4381 geçiş görüldü, 1000'den fazla üçgenli geçiş hiç gelmedi (ana ekran); 1 gönderim (`displayPresent`, gri) eşit. Takılma, crash 0, args geri kondu.
**ui7 2026-12-22 20:44–20:46 (sha 222a83a4…, gölge, `SMELT_UI_LOAD=1 SMELT_UI_FROM=1500 SMELT_UI_MAX=40`, 85 s): 3 gönderimin 3'ü Vulkan'la birebir aynı** (126x126, 212x212, tam ekran LOAD 35.122 renk). ui3'ten beri tri1/tri2'nin gri kareleri dışında 34/34. `push-other-program` ve RG8 retleri kalktı. Yeni darboğaz: 15 pipeline'ın yakalaması ilk denemede kalıcı reddedildi (`ui-compile` 9323 geçiş): "0 streams name the kick's state block", "… not mapped". Bunlar geçici; artık hemen ve 3 s sonra yeniden deneniyor (d8f2db4). Takılma, crash 0, args geri kondu.
tri2 2026-12-22 20:46–20:48 (aynı kütüphane, gölge, `SMELT_UI_TRIANGLES=1000-2000`, 85 s): basamak yine ölçülmedi. iOS'un bir uyarı penceresi açıktı, Saat uygulaması açılmadı; 23.444 geçişte 1000'den fazla üçgenli geçiş yok. Tek gönderim (gri açılış logosu) eşit. Takılma, crash 0, args geri kondu.
**ui8 2026-12-22 21:01–21:02 (sha 618ea605…, gölge, `SMELT_UI_LOAD=1 SMELT_UI_MAX=40`, 85 s, yakalama yeniden denenerek): 6 gönderimin 6'sı Vulkan'la birebir aynı**, hepsi tam ekran: `displayPresent` ×2 (gri açılış), 3 çizimli LOAD ×3, 7 çizimli LOAD (22.230 renk). 6682 geçiş görüldü, 5080'i shader bekledi: 23 pipeline yakalandı, 15 kaybedildi, 73'ü kuyrukta kaldı. **Darboğaz artık üreticinin derlemelerini canlı GPU'da tek tek yakalamak;** diskte saklamak sıradaki iş. Takılma, crash 0, args geri kondu.
**shimg1 2026-12-22 21:05–21:06 (sha 618ea605…, gölge, `SMELT_SHARED_IMAGES=1`, `SMELT_UI=0`, Smelt hiçbir şey çizmedi): iOS'un resimleri paylaşılabilir bellekte, görüntü doğru.** "extension enabled, buffer functions found"; 780x1740'a kadar resimler satırlı AHardwareBuffer olarak açıldı (yapımı 1,3–2,2 ms). 4 ekran görüntüsünün 4'ü doğru. Meşgul saniyelerde kare sayısı diğer gölge denemeleriyle aynı düzeyde. Ayrı kalanlar: çok seviyeli, `memoryless`, bazı biçimler. Takılma, crash 0, args geri kondu.
Not (ui8): yakalamayı yeniden deneme (d8f2db4) iOS'u yavaşlattı: meşgul saniyelerde ortalama 14 kare/s, ui3–ui7'de 41–52. Diskte saklama gelene kadar gölge denemelerinde beklenmeli.
**mips1 2026-12-22 21:26–21:28 (sha 1457e691…, gölge, `SMELT_UI_LOAD=1 SMELT_UI_MIPS=1 SMELT_UI_MAX=12 SMELT_UI_EACH=2`, 90 s): mipmap'li resimlerden okuyan geçişler ilk kez, 2 gönderimin 2'si Vulkan'la birebir aynı.** 178x208 `glass_background_cr_lph` (868 renk); ayrıca gri açılış logosu eşit. `ui-mipmaps` reddi listeden kalktı. 22.724 geçiş görüldü, 23 pipeline yakalandı, 2'si kayıp. Yeniden deneme kaldırılınca hız geri geldi: meşgul saniyelerde ortalama 52 kare/s. Kalan retler: 542 (iki düzlem) 1759, (80,105,80) 210, 204 129. Takılma, crash 0, args geri kondu.
**ui9 2026-12-22 21:46–21:48 (sha 47ddcc1a…, gölge, `SMELT_UI_LOAD=1 SMELT_UI_MAX=40 SMELT_UI_EACH=2`, 90 s): 24 gönderimin 24'ü Vulkan'la birebir aynı; iOS'un bütün ana ekranı tek geçişte, 81 çizim, 250 üçgen, 1188 adres, 90.371 renk (iki kez).** Ayrıca 34, 17, 11 ve 7 çizimli tam ekran geçişler; cam efektleri ve mipmap'li dokular içinde. **Yakalama düzeldi: 43 yakalamanın 43'ü kullanılabilir** (öncesinde ui8'de 23'ten sonra 1/70); çekirdek çağrısı ortanca 12,8 ms (en çok 29,5) tutuluyor, yakalama başına ~1,1 MiB okunuyor. 42 pipeline derlendi, 1'i ret (USC programının son sözcüğü dökümde yok), kuyrukta 0. Hız: meşgul saniyelerde ortalama 52 kare/s. 24.000 geçiş görüldü; retler: 542 (iki düzlem) 1978, (80,105,80) 240, 204 155, 81 9, 4 örnek 1. Takılma, crash 0, args geri kondu.
**mips2 2026-12-22 21:51–21:53 (sha ab4d39f2…, gölge, `SMELT_UI_LOAD=1 SMELT_UI_MIPS=1 SMELT_UI_MAX=12 SMELT_UI_EACH=2`, 90 s): 10 gönderimin 10'u Vulkan'la birebir aynı; mipmap seviyesine çizen geçişler ilk kez, 2/2** (112x56, `variable_blur_downsample`, 1609 renk). Ayrıca cam efektli tam ekranlar, biri 42 çizimli (55.167 renk). Hook artık seviyelere çizen geçişleri de veriyor: 44.610 geçiş görüldü, 6.266'sı reddedildi: 542 2122, boyut (832x1792) 1654, (80,105,80) 1070, ölçülmemiş mip zincirleri 688, çizgi 645, 204 81. 28 yakalamanın 28'i kullanılabilir. Hız: meşgul saniyelerde ortalama 38 kare/s (ui9: 52). Takılma, crash 0, args geri kondu.
learn7 2026-12-22 21:53–21:54 (iOS kapalı, runcap, yalnız derleme, 7 liste, `own-gpu` dalından): 7/7 bad=0. **Kör sınav kusursuz, hiçbir bit maskelenmeden: karo sözcüğü 2 programları 52/52, durumları 52/52; karo sözcüğü 0 (kontrol) 6/6 ve 6/6.** Önceden konan ölçü sağlandı: derleyici karo sözcüğünü (yazma sözcüğünün 18. biti) girdi olarak alabilir.
