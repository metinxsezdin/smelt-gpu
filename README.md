# Smelt

Work towards an independent, direct Metal GPU driver for iDroid (iOS) on the Pixel 10 Pro (PowerVR DXT-48-1536, kernel driver pvrsrvkm 26.1.6967606).

Current path: shaders go iOS AIR -> metal2vulkan SPIR-V -> the vendor compiler on the phone; commands, memory, submit, sync and present are ours.
Our own shader compiler is paused.

State (2026-12-18):
- On the phone: our submit with vendor-compiled programs draws right (`vcown` v2); transfer fill, compute and a triangle without the vendor libraries.
- Inside iDroid's gpu-host (branch `smelt-hybrid`, local only): a hook that records iOS Metal passes, translates them to our command list and
  grabs vendor-compiled programs. Two iOS-on shadow runs done (no crash, no pass accepted yet); a third is next. Replace mode is built but off.
- Decoded from captures (>= 3 values, or both values of a 1-bit field): texture and sampler state, uploads and twiddling (square and non-square,
  FBC), 10-bit targets, compute word 6, MSAA sample fields, home-screen program placement (11 of 12 captured pipelines).
- A field solver (`pvr/tools/solver/`) finds bit fields in captures automatically.

- `HANDOVER.md`: start here (state, rules, next steps); `PHONE-RUNS.md`: every phone run; `INTEGRATION-NOTES.md`: hook and hybrid work
- `METAL-DESIGN.md`: where the driver plugs into iDroid, milestones; `HISTORY.md`: earlier results
- `platform/`: hybrid hook, bridge, vendor grab, present route; `smelt/smelt-cmd/`: command encoding
- `pvr/*-NOTES.md`: instruction set, launch programs, drawing, textures, compute, MSAA, solver
- `pvr/raw*.c`, `pvr/cap*.c`: our own submits and capture tools; `pvr/tools/`: assembler, disassembler, generators, solver

Captured vendor memory, iOS recordings and iOS shaders are not in the repository. Raw submits can reset the GPU or reboot the phone.
