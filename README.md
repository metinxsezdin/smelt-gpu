# Smelt

A direct Metal GPU driver for iDroid (iOS) on the Pixel 10 Pro (PowerVR DXT-48-1536, kernel driver pvrsrvkm 26.1.6967606).
It talks to the GPU's kernel driver itself. The goal is to draw all of iOS without Vulkan.

## State (2026-12-22)

**Works on the phone**
- Smelt draws the last step of every iOS frame (`displayPresent`, 780x1740) straight into the buffer the screen shows, with its own commands, memory,
  submit and sync. Vulkan's draw of that step is left out. Longest run: 1,453 frames in a row, none missed (`shadow122`).
- The frame is read straight from memory shared with Vulkan, with no CPU copy: 7 of 7 screenshots right (`shadow131`, `shadow132`).
- Checked frames are right: `shadow108` and `shadow110` equal Vulkan's picture in every pixel.
- Speed while swiping: 39-83 frames a second. Median of the busy seconds: 60 with Smelt, 62-65 with Vulkan alone (not measured in exactly the same way).

**Not there yet**
- iOS's own UI passes are still drawn by Vulkan, so Smelt is not faster than Vulkan today.
- The shaders in use are compiled by the phone's vendor compiler (iOS AIR -> metal2vulkan SPIR-V -> vendor compiler).

**In progress**
- UI passes: iOS's own ones run on the phone beside Vulkan, only compared: the last 85 of 85 equal Vulkan's picture in every pixel (`ui3` to `own1`), among them the whole home
  screen in one pass (81 draws, 90,371 colours) with its glass effects. Smelt accepts up to 66 % of 17,035 recorded passes so far; every other one is refused by name.
- No copies for the rest of iOS's pictures: the same shared memory as for the frame.
- Our own shader compiler (`compiler/`): it has programs for 30.1 % of the pipeline binds in a recording of iOS's UI, equal word for word to the vendor compiler's.
  The first of them ran on the GPU in one of iOS's own passes, equal to Vulkan's picture (`own1`); it draws one constant colour. A learning loop (`pvr/tools/learn/`) finds new encodings by predicting the vendor's output before seeing it.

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
