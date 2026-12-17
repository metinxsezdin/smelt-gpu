# Smelt

Work towards an independent, direct Metal GPU driver for iDroid (iOS) on the Pixel 10 Pro (PowerVR DXT-48-1536, kernel driver pvrsrvkm 26.1.6967606).

Working on the phone without the vendor's user-space libraries: a transfer fill, compute programs with our own instructions, and one 32x32 triangle.
Shaders around our instructions, launch programs and most command words are still copied from captures of the vendor driver.

- `METAL-DESIGN.md`: where the driver plugs into iDroid, milestones
- `HANDOVER.md`: start here (state, rules, next steps); `HISTORY.md`: earlier results
- `pvr/ISA-NOTES.md`, `pvr/PDS-NOTES.md`, `pvr/GFX-NOTES.md`: instruction set, launch programs, drawing
- `pvr/raw*.c`: our own submits; `pvr/tools/`: assembler, disassembler, analysis

Captured vendor memory (`va.bin`, `tri_va.bin`, `tri.cmd`) is not in the repository. Raw submits can reset the GPU or reboot the phone.
