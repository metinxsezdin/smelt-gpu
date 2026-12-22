# Smelt

A direct Metal GPU driver for iDroid (iOS) on the Pixel 10 Pro (PowerVR DXT-48-1536, kernel driver pvrsrvkm 26.1.6967606).
It talks to the GPU's kernel driver itself. The goal is to draw all of iOS without Vulkan.

## State (2026-12-22)

**Works on the phone**
- Smelt draws the last step of every iOS frame (`displayPresent`, 780x1740) straight into the buffer the screen shows, with its own commands, memory,
  submit and sync. Vulkan's draw of that step is left out. Longest run: 1,453 frames in a row, none missed (`shadow122`).
- Checked frames are right: `shadow108` and `shadow110` equal Vulkan's picture in every pixel.
- Speed while swiping: 39-83 frames a second. Median of the busy seconds: 60 with Smelt, 62-65 with Vulkan alone (not measured in exactly the same way).

**Not there yet**
- iOS's own UI passes are still drawn by Vulkan, so Smelt is not faster than Vulkan today.
- The shaders in use are compiled by the phone's vendor compiler (iOS AIR -> metal2vulkan SPIR-V -> vendor compiler).
- The last screen run (`shadow125`) hung the GPU; it recovered without a reboot. The likely cause is fixed, and the fix has not yet been tried in a screen run.

**In progress**
- UI passes: Smelt builds 149 recorded passes (1,249 draws) offline and they read back like the recordings. Their pixels have not been compared yet; the
  first run on the phone draws beside Vulkan and only compares.
- No copies: iOS's pictures in memory both drivers can use. The kernel accepts such buffers when they are mapped at their whole length (`importq1`).
- Our own shader compiler (`compiler/`): it covers 18.2 % of the pipeline binds in a recording of iOS's UI. A learning loop (`pvr/tools/learn/`, branch `learn`) finds new
  encodings by comparing with the vendor compiler.

## Rules of the work
- No encoding is guessed. A field counts as decoded when 3 or more values were seen and every capture agrees; anything else is a named refusal in the code.
- New GPU work first runs beside Vulkan and is compared (shadow mode). When Smelt refuses a pass, Vulkan's picture stays.
- Raw submits can hang or reset the GPU, or reboot the phone.
- Captured vendor memory, iOS recordings and iOS shaders are not in the repository.

## Where to look
- `HANDOVER.md`: start here (state, rules, next steps). `PHONE-RUNS.md`: every phone run. `AGENTS.md`: rules for coding agents.
- `INTEGRATION-NOTES.md`: the hook in iDroid. `UI-PASSES-PLAN.md`: iOS's UI passes. `EXTERNAL-MEMORY.md`: memory shared with Vulkan and the screen.
- `METAL-DESIGN.md`: where the driver plugs into iDroid. `IOS-SHADER-NEEDS.md`: what iOS's shaders need. `HISTORY.md`: earlier results.
- `platform/`: the hybrid hook, screen path, UI passes, submit. `smelt/smelt-cmd/`: command encoding. `compiler/`: our shader compiler.
- `pvr/*-NOTES.md`: instruction set, launch programs, drawing, textures, compute, MSAA, solver.
- `pvr/raw*.c`, `pvr/cap*.c`: our own submits and capture tools. `pvr/tools/`: assembler, disassembler, generators, solver, learning loop.
