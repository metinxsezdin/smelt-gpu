# Drawing straight into iOS's pictures: design and state (2026-12-22)

The offline half of UI-PASSES-PLAN step 7, by route 3 of `EXTERNAL-MEMORY.md`: iDroid puts textures into AHardwareBuffers in rows (`SMELT_SHARED_IMAGES=1`); Smelt samples them, and
later draws into them, without a copy. Code: `platform/src/uishared.rs` (feature `ui`), switch `SMELT_UI_SHARED`, off by default. **Nothing here has run on the phone.**

Tags: [phone] seen there, [cap] vendor captures, [src] read in source, [off] offline test, [inf] concluded, [?] not known.

## A picture sampled where another driver put it came out BLACK (solved: flags 0x303)
**shadow131 and shadow132 [phone]: with 0x303 the frame in Vulkan's exported buffer is right, with and without Vulkan's draw; with 0x3 it was black. That fits (a) below; the other explanations are no longer needed.** What follows is how it stood before.

shadow127/128 [phone]: the frame sampled in Vulkan's exported buffer was black, fences signalled, no refusal. The same library with the CPU's copy (shadow129) was right. The two runs differ in two things: `SMELT_LATE_DMABUF=0` also makes Vulkan copy into another, ordinary buffer. So nothing shows
yet that its copy ever reached the exported memory.

**Does our job sample elsewhere? Not by its words.** [off, `a_dma_buf_frame_differs_from_a_copied_one_in_its_address_alone`] 14 frames through the kept session and job, once with dma-bufs
(10 buffers over 8 addresses), once with our copies. At every kick all 79 buffers (the texture-state heap included), the TA and 3D commands and the 107 other mappings are equal. One word
differs, the address in the image entry, and it names the picture's mapping, which holds every row. A recorder shows what we send, not what the GPU does with it.

**What the vendor does.** [cap, all 6.16 / 6.33 calls of capshare1 and capshare2] It imports an AHardwareBuffer with 11.0 and maps it with 6.33 flags **0x303**: 32 of 32, targets and sources. Its own
`VkDeviceMemory` too: 196 of 196, host-visible or not. 0x300 is GPU cache mode 3, "incoherent". We mapped with 0x3: mode 0, GPU uncached.

| Explanation | For | Against |
|---|---|---|
| **(a)** Vulkan's writes sit in the GPU's cache; our uncached mapping reads memory | The flags above. iDroid's export is `opaque_fd`, released to `QUEUE_FAMILY_EXTERNAL` ("same driver") [src], so the vendor has no reason to flush [inf]. Our own copy is mapped uncached too, but the CPU writes it | 1,713 frames through 2 buffers of 5 MB and no trace of any older picture in 8 screenshots: lines pushed out of a cache should have reached memory. The GPU's cache size is not in our notes [?] |
| **(b)** The job names something else, or a page is missing | - | The test above. A dropped render (shadow105) is still possible: with `SMELT_ALONE=1` Vulkan clears and does not draw, so a drop is black too |
| **(c)** Texture addresses above what ever worked | Every right picture sampled at 0x80_0400_0000 to 0x80_057f_ffff (the ring). Both black ones lay higher: 0x80_0600_0000 and 0x80_0680_0000 (shadow127/128), and 0x80_1104_1000 in ui1, which imports nothing: its texels, vertices and matrix in the dump look right, its picture is zero | Weak: ui1's vertices and constants lie high too. No reason known: the entry's address field has 40 bits, and the kernel takes such mappings (importq1) |
| **(d)** Vulkan's copy never lands in the exported block, or the descriptor names other memory | Fits a black without any trace of a picture. Never tested | None found in the source: `memory::export` binds one buffer to the memory whose descriptor it gives |

The release is not late [src, metal2vulkan-runtime `submit.rs` `parts`]: it is recorded inside the submission, before the signal we wait for. That holds for the exported *buffer*. iDroid's shared
*images* are never released to anyone (`shared.rs`: "which this does not order").

**Changed here:** pictures of Vulkan's are now mapped with 0x303, as the vendor does (`draw::job::picture_flags`); `SMELT_PICTURE_FLAGS=3` gives the old mapping. This follows the captures. It is **not
shown to cure the black**. The screen's own buffer keeps 0x3, which works [phone].

**Runs that tell them apart**, each with `DMABUF=1 MARK=1` and **`ALONE=0`**, so that Vulkan's picture lies under ours:
| Seen | Means |
|---|---|
| Vulkan's picture, no green square | our render was dropped |
| black with the green square | we read the memory the CPU wrote; Vulkan's writes are missing there: (a) or (d) |
| black without it | we read other memory, or zeros: (c), (d), or the mapping |
| the picture with the square | it works |

The library now also says, for the first 10 such frames and before the mark, what the CPU finds in that memory: `late dma-buf: buffer 1 at 0x8006000000: the CPU sees N of 1325 sampled pixels not black`.
N large and the screen black: Vulkan's copy is in memory, and the fault is our mapping, address or sampling. N = 0 while iOS shows a picture: the copy is not there, so (a) or (d), and not (c).

First the old library, or the new one with `SMELT_PICTURE_FLAGS=3`; then the same with 0x303. For (c) alone: the copying path (`DMABUF=0`) with `guest_tex::GUEST_TEX_BASE_VA` at 0x80_0600_0000.

## How a picture gets a GPU address
- `RecTexture::shared` gives {number, descriptor, offset, bytes a row, bytes, `VkFormat`, size}. `Picture::of` checks it, or refuses by name.
- **Source:** the whole memory is mapped at a free address from 0x80_4000_0000 up (64 KiB steps, one mapping per memory number even if two textures share it). Its image entry holds that address
  and the row length. Textures that are not shared are copied into the job as before.
- **Target:** at 0x80_0080_0000, where the target always was. The end-of-tile program holds address bits 12 to 25 only (`size::usc_addr_words`), so a target elsewhere is refused.
- `uipass::check_beside` holds that no buffer of the job, no GPU-only buffer and no other picture lies under one, and that every entry is its own picture's. `run_replay_to` checks again
  (`draw::job::lost`) before the first call to the kernel.
- The partial-render program's store address is ours to choose (nothing is allocated there). The vendor's rule would put it under our target at 100x36 and 300x300: every size now uses 780x1740's.

## Sizes, rows and formats
| | Taken | Evidence |
|---|---|---|
| Source | BGRA8, RGBA8, RGBA16F, any row length | [cap] 14 AHardwareBuffer sources; the entry equal but for the address [off] |
| Target | BGRA8 at 32x32, 64x64, 100x36, 300x300, 780x1740, any row length, CLEAR and LOAD, always in iOS's 3-attachment layout | [cap] ap3_* at 3 sizes and rows; TA and 3D command, image states, end-of-tile and partial-render programs equal but for addresses [off] |

- What follows the row: 3D +0x10c and the stride of the image states. Everything else follows the width.
- **With several attachments the vendor rounds the render size up to 8** (TA +0x84, 3D +0x68 to +0x88). A shared target gets those words. The older path (`uipass::build`, `ReplayKicker::finish`)
  sends the exact size in the same layout; displayPresent ran that way.
- 99 of the 149 recorded passes we can build have such a target size.
- smelt-cmd now builds RGBA8 and RGBA16F alone (CLEAR) and iOS's 3 attachments (CLEAR, LOAD) in longer rows, word for word (capshare2).
- **Refused:** BGRA8 sRGB in longer rows (1 of 3 values), 2 attachments with RGBA16F LOAD, other target sizes, a view of another format or size than its image, an offset in the memory, a pass
  that samples its target's memory under any name.

## Order between Vulkan and Smelt
**Reading beside Vulkan (`SMELT_UI_SHARED=1`, `uishared::beside`).** The pass's own copies are ready only when its command buffer completed, so everything the pass sampled was written by then. After it
nothing holds iOS back: it may write a texture before we read it. So the CPU compares each shared texture with its copy before the submit and after it. Different before: no submit (`shared-moved`: written since, or Vulkan's writes are not visible). A
DIFFERENT picture counts only if the textures are still the same.

**Writing (`uishared::into`).** Needs a `Turn`:
1. Everything of Vulkan's up to the pass completes, and it hands the pictures over. Smelt waits for that, 100 ms at most.
2. Smelt imports, submits, waits for its fence.
3. Smelt ends the turn; Vulkan takes the pictures back and goes on. Later readers wait here, not for a fence of ours.

- The turn ends on every way out (a drop guard), with one of three words: Drawn, Untouched (nothing was submitted), Broken (hung, late, or refused at the import).
- No turn: refused, `shared-fence`. `turn::into` gives it iDroid's.
- While Vulkan is held, none of its copies ever gets ready. So every texture must be shared, or the pass is refused (waiting would be a deadlock).
- If Vulkan drew the pass first, a LOAD pass would blend twice: refused. LOAD needs Vulkan's draws left out.
- Waiting is the CPU's on both sides. Fences between the drivers (binary semaphores give and take sync files [phone, memq1]) come later: they save time, not correctness.

## Lifetime
An import lives as long as its job: mapped before, unmapped after the fence. Nothing is kept, so a freed or reused texture cannot be met again. The record keeps the texture and its descriptor open, and our
region keeps the record. Keeping imports between jobs, by memory number, is for later (`Session::bring` does it for the screen's frames).

## When something goes wrong
| | What happens |
|---|---|
| Wrong pitch, short length, format, size, offset | Refused before any connection is opened |
| Import refused, or another length than the kernel's | No submit; the executor and `SMELT_UI` end for the process; the record is never freed |
| No fence in time (hang) | The same, and the connection, the mappings and the pictures stay for good |
| Fence after the limit | As a hang; our picture may be whole, but the turn ends Broken |
| Vulkan's turn does not come | Refused, nothing submitted |

After Broken iOS's picture may be half drawn until iOS draws it again.

## The turn (iDroid's half, written 2026-12-22, not on the phone)
Two patches against the working copies in `$PVRSP/hybrid/turn/` (`metal2vulkan-turn.diff`, `reims-vgpu-turn.diff`; not in iDroid's tree yet), Smelt's side in `platform/src/turn.rs`. Off unless
`SMELT_SHARED_TURN=1` in shadow mode with `SMELT_SHARED_IMAGES=1`; off, no event is made and nothing is split. (rt has no cargo feature for it: its part does nothing until `encode_turn` is called.)

**What was wrong or missing in the four points first asked for here** [src]:
| Asked for | Found |
|---|---|
| 1. Every submission hands shared images over (`Aliases`) | Not needed for each. An image only Vulkan uses never has to leave its queue family; as an exported plane it would also lose its zeroing, its copies' layout and its views of other formats (`Image::surface`). Only a turn hands over: release to FOREIGN in the general layout before it, acquire after it |
| 2. One event, 2n - 1 and 2n | **Wrong.** A host value reaches every wait at or below it and swallows every signal at or below it (`event.rs`, `submit.rs` `stage`, `ready`): the next turn's signal ends this turn's hold, and a hold ended early looks like "Vulkan is there" to Smelt. Two events for each turn, one the GPU's, one the host's |
| 2. The queue waits | Not enough. rt lets other queues past an event wait. iDroid keeps the order of what a process's queues share by commit order alone (`RGFX_FEATURE_COMMIT_ORDER`), so a later command buffer would read the target before it is drawn. While a turn is on, rt sends no command buffer of any queue |
| 3. 300 ms | Right, and it must not be kept by rt's completion thread, which may itself wait for Smelt (`Offload::finish`). It says when iOS goes on, not that Smelt stopped: a job still running then writes beside Vulkan. So Smelt gets no turn with less than a third left, and after one limit reached there are no more turns |
| 4. No copies of such a pass | Not enough. Smelt waits up to 2 s for the copies of *another* pass, whose command buffer may be this one. No turn while any copy is awaited, nor while a scratch draw runs (Smelt's compiles wait for one) |
| - | **Missing: a way back when Vulkan's draw was left out.** `set_self_drawn` is asked at each draw, the turn is given at the pass's end, and refused later still. Then the pass is in nobody's picture, and iOS may keep that picture for long. The log says `HOLE`. See below |

**What ends a turn**, once, under one lock: Smelt's word; Smelt letting go of the record; the limit; the command buffer's end or drop; a lost device; an executor that did not take the pass. rt holds the
wait on the CPU (the submit thread), so the GPU never waits and no job times out for it.
**One turn at a time**, but up to 4 in one command buffer: there the order is the commands' own. Two command buffers' turns could wait for each other through an event of the guest's.
A present waits for the turn as everything does: at most the limit once, then never again in the process.

**Leaving Vulkan's draw out, without a hole** (design, not written). Turn the order round: signal, wait, *then* Vulkan's pass in a segment of its own, and what follows in another. rt submits a segment only once its
wait is met, so by then Smelt has answered: after `Drawn` the submit thread leaves that segment's command buffer out, after anything else it goes, and the picture is Vulkan's. That also gives LOAD passes, which
Smelt cannot draw over Vulkan's. To settle first: the segment must hold nothing but the pass (no copies of `crate::over`, no moves of `crate::alias`, neither timestamp), and the turn is then encoded before the pass's
draws are known.

## Not proven
- Everything on the phone: `SMELT_SHARED_IMAGES=1` itself has never run there, nor sampling an AHardwareBuffer's memory through a mapping of ours (0x303 is shown for an exported `opaque_fd` buffer, shadow131), nor sampling at 0x80_4000_0000, nor a target with rows longer than its width as built here
  (the screen's target is made as wide as its row instead).
- The turn: that rt's hold, the hand-over to FOREIGN and the taking back do on PowerVR what the source says; what a turn costs (how long a hold takes, what holding every queue does to the frame rate);
  that iOS sends its UI passes in command buffers where a turn comes within 100 ms of the pass's end. Offline only the rules are tested, with events of a test's own. rt's own test of the hold
  (`every_device_holds_all_later_commits_at_another_drivers_turn`) needs a Vulkan device and was compiled, not run.
- Whether the CPU may map a gralloc dma-buf to compare it (`look`). If not, the log says so and a DIFFERENT stays open.
- Scaled filtering is right in the vendor's pictures; our own job never did it on such a source.

## First runs, in this order
1. **The black frame**: done, shadow131 and shadow132.
2. **Counting only, no submit of ours:** `SMELT_HYBRID=shadow SMELT_SHARED_IMAGES=1`, without `SMELT_UI` and `SMELT_HYBRID_KICK`. The log must show `smelt-shared: ... extension enabled, buffer functions found`, images
   made in rows, `smelt-shared: passes` with targets and sources, and no crash; iOS must look right. It tells which sizes are worth capturing.
3. **First shared pass:** the same with `SMELT_UI=1 SMELT_UI_SHARED=1 SMELT_UI_MAX=2`. Shadow mode: nothing of iOS's is written; two submits at most, the limits of the UI path unchanged (5 ms from
   the kick's return, 20 ms in all). The log must show, in this order: `submit 1: EQUAL`; `submit 2: shared: ... N of M textures in place`, N at least 1; `submit 2: shared: EQUAL`. If DIFFERENT, its line says
   whether a texture was written since. Look at the pictures in `SMELT_UI_DUMP`, too: a count says nothing. Stop at `STOP:`, any `hang`, a reboot or lost adb.
4. **Turns without a job of ours:** `SMELT_HYBRID=shadow SMELT_SHARED_IMAGES=1 SMELT_SHARED_TURN=1 SMELT_UI_TURN=end SMELT_UI_TURN_MAX=20` (library with feature `turn`). Nothing is submitted by us and nothing of
   iOS's is written. The log must show `turn: on, at most 300ms each`, `probe: End`, 20 times `pass N: Vulkan came after ..., in time: true; ... the CPU sees X of Y words not zero` with X above 0, and
   `over: Smelt(Untouched)`; no `STOP`. iOS must look right and stay smooth.
5. **The limit:** the same with `SMELT_UI_TURN=never SMELT_UI_TURN_MAX=1`. One pause of 0.3 s; `over: Limit(true)`, then `STOP: no more turns`; iOS goes on.
6. **Beside, in a turn:** `SMELT_UI=1 SMELT_UI_TURN=beside SMELT_UI_MAX=6` (needs the lines for `uilive.rs`). `turn: EQUAL` for a shape that came out equal by copies. Our target, their sources; nothing of iOS's is written.
7. **Into iOS's own image:** `SMELT_UI_TURN=into`, only after 4 to 6 and with **the user's yes for that run**. A shape is drawn there only once it came out equal in a turn of the same process. CLEAR passes over Vulkan's own picture, so a turn refused before our submit leaves Vulkan's; one that breaks off after it may leave a mixture until iOS draws again.
