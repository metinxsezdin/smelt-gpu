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
