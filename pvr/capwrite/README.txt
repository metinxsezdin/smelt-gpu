capwrite: a kernel that writes a BGRA8 picture, beside a pass that draws the same one. Vendor's driver only, our own GLSL, no iOS code, NO SUBMIT OF OURS. NOT run yet; predictions frozen before any run.
Source: pvr/capwrite/ (capwrite.c, shaders, make.sh). Why: pvr/GPU-TIME-NOTES.md, section 7. 49 jobs: 1 query, 42 with memory (va), 6 with the calls (log). iOS must be off. Nothing on the screen.

WHY. The small levels of iOS's blur chains (16x7 to 128x56, 68x72 and smaller, 104x32 and smaller) could be dispatches of one compute kick in place of 11 passes a frame. What we lack: how a kernel's
picture is described to the GPU, more than three dispatches in a kick, and whether a dispatch's bytes are the pass's. The last one decides: our bar is every byte.

EACH JOB: two submits. First the passes (clear, fill, the function into picture A). Then one command buffer: the dispatches into picture B, and both pictures copied for the CPU. 48 jobs x 2 = 96 submits at
most, all the vendor's; the program waits 2 s at most for each. A job whose picture the device does not make says SKIP and sends nothing.
  q                what the device allows
  r_* o_*          one level, a slope: the kernel's picture in rows (as a shared target of iOS's) or in the driver's own layout: 64x28, 16x7, 100x36, 34x36
  h_1 h_2, hr_*    rounding: all 16,384 half floats from 0 to 2; 32 floats to each side of the 255 places where the byte changes
  l_1 to l_3       one level of four from the one before it (thirteen reads, nearest, our weights)
  c_2 to c_6       2 to 6 dispatches with barriers, each level from the one before: 512x224 downwards;  s_68x72: iOS's other chain, three levels
  with an `a` behind the letter: the same through an RGBA8 view of the BGRA8 picture, red and blue exchanged by the kernel; without it through a BGRA8 view and no format in the shader
  *_log            the kicks and their commands, which the memory dumps do not hold

PREDICTED (pred.txt holds the same, one a line, for the score)
  1 the RGBA8 way is allowed in the driver's own layout. NO PREDICTION for BGRA8 itself, nor for rows.
  2 every job that runs: PASS, the kernel's bytes are the pass's, in h_1 too. h_2 I expect the same and am least sure of.
  3 the stream: n times [shared data, kernel], the two barrier blocks between two, for 4, 5 and 6 as for 2 and 3; kernel words 3 and 4 = groups - 1; word 7 = 7 << 20 | 7 << 10
  4 one compute kick (129.8) a command buffer, whatever n is
  5 the written picture is one more descriptor in the shared data and an entry of the texture heap with width - 1, height - 1, address and level where a sampled picture's entry has them. NO PREDICTION of its other bits

THE BARS
  PASS in all a-jobs or all others at every size and level     the bytes are no obstacle; then the entry is decoded (3 sizes and 3 levels are there for each field), then a job of ours is worth a design
  DIFFERENT in h_1 or h_2 alone                                 the rounding differs: the way is dead for bit-for-bit, unless the kernel can round itself: `MODEL` in the output says which rounding each has
  DIFFERENT by more than 1, or in a slope                       our program or its order is wrong; nothing is learned about rounding
  SKIP in rows both ways                                        a shared target cannot be written so; only the chains in heaps could go
NOT SHOWN by it: iOS's own blur program as a kernel (its half arithmetic); that a job of ours works; time (vkrows has it for this kind of work: 10 us a dispatch beside its pixels).

TRIED on the Mac before (logs/): KosmicKrisp 43 of 43 PASS, rows too; SwiftShader 31 PASS, 12 SKIP (it has no storage in rows). A kernel wrong in one pixel is found. There both write halves exactly; between two
halves both the pass and the kernel of KosmicKrisp are 190 bytes of 16,320 off exact rounding, the same ones: so the question is a real one, and only the phone answers it for the phone.

RUN (coordinator only, iOS off, phone dark; no submit of ours, some 2 minutes), with the lock, PHONE-STOP and iOS check of AGENTS.md around it:
  export PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/capwrite && shasum -a 256 -c SHA256SUMS) && python3 pvr/sh/runcap.py $PVRSP/capwrite --phone /data/local/tmp/smeltcapwrite
