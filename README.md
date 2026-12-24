# Smelt

A direct Metal GPU driver for iDroid (iOS) on the Pixel 10 Pro (PowerVR DXT-48-1536, kernel driver pvrsrvkm 26.1.6967606).
It talks to the GPU's kernel driver itself. The goal is to draw all of iOS without Vulkan.

## State (2026-12-24)

**Works on the phone**
- Smelt draws the last step of every iOS frame (`displayPresent`, 780x1740) straight into the buffer the screen shows, with its own commands, memory,
  submit and sync. Longest run: 1,453 frames in a row, none missed (`shadow122`).
- iOS's own UI passes, home screen and Settings, run on Smelt beside Vulkan and are compared pixel by pixel. Today's runs: 691 of 691, 709 of 709, 593 of 593 and 612 of 612
  equal (`joint1`, `joint3c`, `kinds1`, `joint4`). Blur chains, two-plane pictures, RGBA16F, lines and points are among them, and up to 4,000 triangles a pass.
- In iOS's own images: 139 passes drawn by Smelt in Vulkan's stead (`step4d`, `step4e`). `step4e` stopped early on a lost turn; the cure is in, the longer run is still to come.
  Dry, where Vulkan draws over it afterwards: 235 of 235 equal with 4,000 triangles allowed (`tri4dry`).
- Our own shader compiler: its fragment programs cover 68.1 % of the fragment binds in a recording of iOS's UI, each shown equal inside iOS. The blur step, 4.2 % more, equals iOS's
  own program bit for bit in a test without iOS (`blurpic2`). Seven pieces captured from the vendor's compiler are read from files outside of git.
- The GPU can read iOS's vertex and constant buffers where they lie, without a copy (`hostbuf`, 12 of 12 right), and pictures of ours can be put into single levels of
  iOS-like images, also when these share memory (`land1`, `over1`).

**Not there yet**
- iOS's UI is still drawn by Vulkan in everyday use. Smelt is not faster than Vulkan today.
- Three quarters of iOS's passes go into images that are not shared with us, most of them blur chains. The way there is proven without iOS and is being built into iDroid.
- Vulkan still makes the memory, orders the work, compiles what our compiler does not cover, and shows the frame.
- Still refused or not shown: passes with a depth buffer, ASTC pictures (both written, waiting for their run), the 3D wallpaper.

**Towards 120 frames a second** (8.3 ms a frame; reckoned from measurements and one recording of iOS, not a measured frame rate)
- CPU: one pass took about 8 ms this morning, nearly all of it on the CPU. With jobs that are kept and only patched (a fifth to a quarter of the time on a Mac), buffers read in
  place and several passes in one turn, Settings needs about 9 to 10 ms a frame on one thread and fits on two. These parts are being built.
- GPU: 4.7 to 7.6 ms a frame in Settings if passes are kicked in a row and small ones get a target of their own size; the vendor's driver needs 7.1.

## Rules of the work
- No encoding is guessed. A field counts as decoded when 3 or more values were seen and every capture agrees; anything else is a named refusal in the code.
- New GPU work first runs beside Vulkan and is compared (shadow mode). When Smelt refuses a pass, Vulkan's picture stays.
- Raw submits can hang or reset the GPU, or reboot the phone.
- Captured vendor memory, iOS recordings and iOS shaders are not in the repository.

## Where to look
- `HANDOVER.md`: start here (state, rules, next steps). `PHONE-RUNS.md`: every phone run. `AGENTS.md`: rules for coding agents.
- `INTEGRATION-NOTES.md`: the hook in iDroid. `UI-PASSES-PLAN.md`: iOS's UI passes. `EXTERNAL-MEMORY.md`: memory shared with Vulkan and the screen.
- `VULKAN-FREE-PLAN.md`: what stands between us and no Vulkan. `SHARED-TARGETS.md`: drawing into iOS's own images, and where the time goes.
- `METAL-DESIGN.md`: where the driver plugs into iDroid. `IOS-SHADER-NEEDS.md`: what iOS's shaders need. `HISTORY.md`: earlier results.
- `platform/`: the hybrid hook, screen path, UI passes, submit. `smelt/smelt-cmd/`: command encoding. `compiler/`: our shader compiler.
- `pvr/*-NOTES.md`: instruction set, launch programs, drawing, textures, compute, MSAA, solver.
- `pvr/raw*.c`, `pvr/cap*.c`: our own submits and capture tools. `pvr/tools/`: assembler, disassembler, generators, solver, learning loop.
