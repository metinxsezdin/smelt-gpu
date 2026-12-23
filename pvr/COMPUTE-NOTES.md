# Compute on the new path (vendor compiler for shaders, our command side)

## 2026-12-18: census, conversion, first capture job (prepared, not run)

- run1 recording (m0_census.py, --top 100000): 8,372 compute pipeline creations, 814 distinct compute pipeline states;
  only 37 are ever bound (setComputePipelineState 1,639 binds), 659 compute encoders, 2,083 dispatchThreadgroups + 6
  dispatchThreads. 37 kernels from 4 libraries (31 MPS image kernels, 2 MPS matrix, 2 + 2 others), against the 24,472
  kernel functions in the iOS metallibs. Most bound: MPSMatrixCholeskyPivot 216, MPSMatrixCholeskyMatrixVectorUpdate 215,
  lanczosVertical/HorizontalScale 180 each.
- metal2vulkan (scratchpad drv, compute mode, runtime-floor profile): 34 of 37 convert and pass NDK spirv-val vulkan1.2;
  3 refused (lanczosVerticalScale, lanczosHorizontalScale: imageblocks; renormalizeFromMPSImageEdgeModeZeroRW: storage
  texture format). Outputs stay in the scratchpad (vcomp/compute/), never in git.
- pvr/captrim2vc.c: compute variant of captrim2v for the vendor capture of MPSMatrixCholeskyPivot (no descriptor
  sets; 72-byte push block of biased buffer addresses + bounds; spec constants 0-7). Expected words derived from the
  module's SPIR-V (header of the file). Capture dir vcomp/compute/cap, job m2v_chol, not run yet.
- runcap.py checks tri.vert/tri.frag.spv only; the compute dir carries empty placeholders. Follow-up: a comp= check.

Command side, what exists vs missing for compute:
- Have: pvr/rawcompute.c submits one CDM kick through the pvrsrvkm bridge without vendor libraries (compute context,
  KickCDM, wait, readback), with vendor-prepared buffers from va.bin or our own control stream/PDS/USC (--submit-own);
  tools/pds.py builds own PDS/stream records; vadump captures at KickCDM.
- Missing: smelt-cmd has no compute at all (render passes, draws, PDS for 3D only); no CDM control-stream encoder for
  arbitrary workgroup counts/sizes, no push-constant/shared-register upload for compute, no threadgroup (local) memory
  setup, no multiple dispatches per kick, no barriers between dispatches, no indirect dispatch; the vendor USC/PDS of
  a real kernel (this capture) is not yet seen.

## 2026-12-18: smelt-cmd compute.rs (offline, no phone)

- `smelt/smelt-cmd/src/compute.rs`: CDM stream encoder ([sd, kernel] x n + write-back + 2 type-3 blocks), shared-data
  program assembler (DOUTD common-store DMAs + optional USC start, Slots packing), `check()` refusals, `NEEDED` list.
  Tests rebuild the stream, shared-data code+data and write-back program word for word from a1, a2, g2, off, op, pad
  and m2v_chol (2 dispatches; read from $PVRSP at run time, skipped if absent): 7 of 7.
- New finding: m2v_chol is 2 dispatches in one kick = [sd, kernel, sd, kernel, wb, t3, t3]; same kernel PDS, sd data
  0x1f000/0x1f030; no extra block between them (Vulkan had no barrier between the dispatches). Its sd program DMAs a
  72-byte push block as ao 14 bsize 18 + ao 34 bsize 24 and starts a USC task (sd K0 data size 3).
- Measured (>=3 values): DOUTD ao 0/6/14/34, bsize 3/8/18/24; K0 data size ceil(words/4) 1/2/3; data packing.
  Group count x-1 in word 3: dumps give only 0, 1; g5 (5 groups) by run result, no dump -> accepted 1..=5 only.
- Refused: x>5, y/z != 1, group size != 32x1x1, threadgroup memory != 0 (no stream field moves), >2 dispatches,
  barrier between dispatches, indirect dispatch. Word 6 (sd 0x02000001/0x02000004, kernel 0x1000/0x80001001) and the
  kernel K0 are copied per capture shape (SHAPE_SUB, SHAPE_PUSH), meaning unknown.
- One vendor batch to lift them (not prepared): x 3/7/64, y 2/3/5, z 2/4; group size 16/64/128 + non-1 y/z; local
  memory 512/2048/8192 B; push 4/16/128 B; 3-4 dispatches with/without compute barrier; indirect dispatch.

## capmix2c (2026-12-18, offline decode; 5/5 PASS on the phone)
- Kernel block (0x8000378020): word 3 = groups x - 1 (2, 6, 63) -> MAX_GROUPS_X 64; word 7 = (gs - 1) << 20 (15, 63, 127).
- Kernel word 6: 0x40001001 at gs 16, 0x1001 at 64 and 128 (same kernel); K0 0x1085, 0x101085 at 128. With the old
  0x1000 (pvrcompute gs 32) and 0x80001001 (m2v gs 32) no rule explains the top bits (32, 0, 0, 0, 64): still copied
  per shape (SHAPE_SUB/SHAPE_PUSH), group sizes other than 32 refused. Shared-data word 6 0x02000001 in all five.
- Word 6 (2026-12-18, offline): kernel values 0x1000/0x80001001/0x40001001/0x1001 come from two kernels and three
  group sizes; no field is explained by all captures, so not decoded (SHAPE_SUB/SHAPE_PUSH kept). Batch prepared, not
  run: $PVRSP/capcw6 (pvr/tools/gencw6.py, 8 jobs): capmix2c kernel at gs 1/8/16/32/256/512/1024 x7 + gs32 x1.
- capcw6 (2026-12-18 04:40, 8/8 PASS): kernel word 6 = 0x04001001/0x20001001/0x40001001/0x80001001 (x7 and x1)/
  0x1001/0x1001/0x1001 at gs 1/8/16/32/256/512/1024. Decoded for this kernel class: word 6 = 0x1001 | (gs mod 64) << 26
  (bits 26..31; 9 group sizes, also m2v_chol's 0x80001001 at 32, capmix2c 16/64/128). Group count x does not move it.
  Kernel-dependent, refused: the pvrcompute sub_3_4 kernel has 0x1000 at gs 32 (bit 0 and bits 26..31 clear) - which
  kernel property sets bit 0 / gates the field is unknown. smelt-cmd: Shape::own_kernel(gs); SHAPE_SUB/SHAPE_PUSH kept
  as copied. K0 bit 20 (0x101085) set at gs 128/256/512/1024, clear at 1..64: not used yet (group size != 32 still
  refused). Shared word 6 0x02000001 in all 8. Test compute::tests::capcw6_kernel_word6.

## K0 bit 20 decoded, group sizes accepted (2026-12-18, offline)
- capcw6 (8) + capmix2c (5): the whole stream (5 blocks, 40 words) differs between captures only in kernel word 3
  (groups x - 1), word 6 (0x1001 | (gs mod 64) << 26), word 7 ((gs - 1) << 20) and kernel K0 bit 20. Bit 20 (0x101085 vs
  0x1085) clear at gs 1/8/16/32/64, set at 128/256/512/1024; only that bit flips (1-bit rule). Threshold bounded only
  to 65..=128: smelt-cmd sets it at gs >= 128 and refuses 65..=127 by name ("unmeasured gap").
- smelt-cmd compute.rs accepts group size x 1..=64 and 128..=1024 (y/z = 1); gs != 32 needs the own-kernel class shape
  (Shape::own_kernel), else refused. SHAPE_SUB/SHAPE_PUSH kept as copied. Test capcw6_kernel_word6 rebuilds all 13
  streams plus shared-data code/data word for word (constants DMA is 4 words in the gs 512 build, 3 elsewhere: a
  compiler output, passed as input).

## capluma (2026-12-23, prepared, not run): what iOS's two UI kernels need
- run1, all 10 compute encoders of the UI part: compute_average_luma with 2x1x1 (once 1x1x1) groups of 32x32x1 threads, 16384 bytes of threadgroup memory, one picture, two buffers; then
  compute_sum_luma, one group of one thread, 16 bytes, bound to the buffer range the first one wrote. So the second dispatch depends on the first [recording].
- Package `$PVRSP/capluma` (42 jobs, 37 va and 5 log) by `tools/gencapluma.py`, program `capluma.c`, reader and score `tools/lumaread.py` (it finds the one stream in each of the 14 older
  compute captures). Predictions frozen, sha256 of pred.txt 22480321.... Threads and groups in y and z are predicted; threadgroup memory, a barrier and pictures are open questions.
- The jobs' results were worked out by the program and tried on the Mac: KosmicKrisp 37 of 37 PASS; SwiftShader 32 PASS, 5 SKIP (its limit of threadgroup memory).
