# Moving iOS's own UI passes to Smelt: plan (2026-12-22)

From a read-only study by a helper agent. [V] verified in source, dumps or logs by it; [I] inferred; [C] needs a capture. Not re-checked line by line.

**The biggest risk is who owns the textures, not the shaders.** iOS's IOSurface and offscreen textures are Vulkan's own images in the vendor's compressed layout, not
shared memory [V]. Steps 1-6 make correct pictures but take almost no work from Vulkan, so no speed. **Do step 7's check first.**

## The push block (offline, 16 grabs of shadow103/104)
Rule: metal2vulkan `lower/push.rs` `tail_layout`. displayPresent [V]: +0, +8 buffers less 2^31; +0x10 `ZeroAddress` (16 zero bytes, was 0x8002386000);
+0x18, +0x38 `SlotBounds` {bind offset, length}; +0x40 texture {index, word}; +0x48 constexpr sampler; +0x64 `TailWord` 0.
- `SlotGuestBase`: buffer = address + offset - 2^31, texture or sampler = {our index, word}, nil = 0. Keep the scratch value of `ConstexprSampler`, `FetchedColor`,
  static `VertexBufferStride`, `StencilBit`. `ArgumentTableAddress`: a 16-aligned block with the spilled fields (past 248 bytes in the vertex stage, 256 in the fragment [C]).
- From the encoder or pass: `AlphaTestReference`, `ViewportCount`, `RenderTargetArrayLength`, `DepthRangeFold`, stride per bind. Everything else: a named refusal.

**State 2026-12-22 06:10.** Step 1 done (both bugs were real, `5459756`). Step 3 written and tested offline (`platform/src/pushbind.rs`): the push blocks of all 16 recorded
scratch draws come out word for word (296 words predicted, 41 kept from the scratch draw). Limit: those draws bind one buffer and one sampler to every slot, so
swapped slots would not show. Step 2 is three diffs in `$PVRSP/hybrid/pushbind/`, not applied yet (they go in after the shared-pictures diffs). Not wired: `vcown::scratch_texture` must
take several images and every sampler element; `RecPipeline.push` through `bridge::push()` to `IosDrawPlan`; then `pushbind::locate` + `write` in `IosExec::kick` in place of
`bind_present_vertices`. "nil = 0" below is wrong for buffers: an unbound slot is refused.

## Steps
1. Two bugs to fix: `ProgKey` (`hybrid.rs`) and `PhoneDraw` leave out blending, write masks and the vertex layout, so the cache can return a wrong program;
   `IosExec::layout` drops ISPA bit 25 and rebuilds it from c0's blend alone.
2. iDroid patch: `RecPipeline` gets the push fields, blocks, length and bindings; full sampler descriptors, texture word and swizzle.
3. A generic binder in place of `bind_present_vertices`; image and sampler elements per draw. Test: predict all 16 push blocks.
4. Vertex fetch: patch every address in the data (stride, {address, size}, control, extra addresses); real index records.
5. Several draws: through `draws::operands_from` and `layout_prog`, not `place_many`. The grabs hold iOS's own streams, up to 132 draws, to test against.
6. Shapes. Open [C]: viewport change with a pipeline change, 2-attachment LOAD, linear 780x1740 with 3 attachments, more than 3 pipelines a pass, RGBA16F c0, sRGB c0.
7. **Own the targets.** Candidate [I]: IOSurface and offscreen colour textures as linear dma-bufs (`new_exported_surface`) that both drivers use (our 11.0 import works).
   First ask the vendor's Vulkan whether it exports dma-bufs and takes such images in place; then measure the lost compression.
   The question to run and the route for each answer: `EXTERNAL-MEMORY.md`.
8. Other pipelines: the fixed pair covers 6 % of frames; with edr_scale, luma_boost and glass_background_cr 69 %; with glass_background_all 87 % (relative weights).

Smallest useful set: displayPresent, the final composite, every pass it samples from, and textures the CPU uploads.
`samples=` in the chain log counts bound textures, not MSAA (HANDOVER section 9 misreads it).
