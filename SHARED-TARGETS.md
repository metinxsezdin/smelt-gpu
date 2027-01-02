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
- If Vulkan drew the pass first, a LOAD pass would blend twice: refused. LOAD needs a turn in Vulkan's stead.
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
`SMELT_SHARED_TURN=1` (after passes) or `=instead` (in Vulkan's stead, too) in shadow mode with `SMELT_SHARED_IMAGES=1`; off, no event is made and nothing is split. (rt has no cargo feature for it: its part does nothing until `encode_turn` is called.)

**What was wrong or missing in the four points first asked for here** [src]:
| Asked for | Found |
|---|---|
| 1. Every submission hands shared images over (`Aliases`) | Not needed for each. An image only Vulkan uses never has to leave its queue family; as an exported plane it would also lose its zeroing, its copies' layout and its views of other formats (`Image::surface`). Only a turn hands over: release to FOREIGN in the general layout before it, acquire after it |
| 2. One event, 2n - 1 and 2n | **Wrong.** A host value reaches every wait at or below it and swallows every signal at or below it (`event.rs`, `submit.rs` `stage`, `ready`): the next turn's signal ends this turn's hold, and a hold ended early looks like "Vulkan is there" to Smelt. Two events for each turn, one the GPU's, one the host's |
| 2. The queue waits | Not enough. rt lets other queues past an event wait. iDroid keeps the order of what a process's queues share by commit order alone (`RGFX_FEATURE_COMMIT_ORDER`), so a later command buffer would read the target before it is drawn. While a turn is on, rt sends no command buffer of any queue |
| 3. 300 ms | Right, and it must not be kept by rt's completion thread, which may itself wait for Smelt (`Offload::finish`). It says when iOS goes on, not that Smelt stopped: a job still running then writes beside Vulkan. So Smelt gets no turn with less than a third left, and after one limit reached there are no more turns |
| 4. No copies of such a pass | Not enough. Smelt waits up to 2 s for the copies of *another* pass, whose command buffer may be this one. No turn while any copy is awaited, nor while a scratch draw runs (Smelt's compiles wait for one) |
| - | **Missing: a way back when Vulkan's draw was left out.** `set_self_drawn` is asked at each draw, the turn is given at the pass's end, and refused later still. Then the pass is in nobody's picture, and iOS may keep that picture for long (log: `HOLE`). Hence the fifth change, below |

**What ends a turn**, once, under one lock: Smelt's word; Smelt letting go of the record; the limit; the command buffer's end or drop; a lost device; an executor that did not take the pass. rt holds the
wait on the CPU (the submit thread), so the GPU never waits and no job times out for it.
**One turn at a time**, but up to 4 in one command buffer: there the order is the commands' own. Two command buffers' turns could wait for each other through an event of the guest's.
A present waits for the turn as everything does: at most the limit once, then never again in the process.

### The fifth change: Smelt in Vulkan's stead (`SMELT_SHARED_TURN=instead`)
The turn goes *before* the pass, and Vulkan's pass is dropped only if Smelt said Drawn in time. Vulkan always records the whole pass, so any other answer leaves its picture. In the command buffer:

| Segment | Holds | Goes |
|---|---|---|
| hand-over | a copy of what the pass loads, the release, the signal | always |
| taking back | waits for Smelt; the acquire | always |
| restore | the copy back into the target | unless Smelt drew |
| the pass | Vulkan's pass, alone | unless Smelt drew |
| what follows | the rest | always |

- rt opens the pass's segment as the pass begins (`set_aside`), with three empty ones ahead of it, and fills those only if the pass gets a turn (`encode_turn_before`, at its end). Without a turn they cost one split.
- **One decision.** iDroid ends the turn under its lock; only that ending sets the word, before it lets the wait go. rt reads the word as it stages the pass, which it does only after that wait. A later "drawn" is told
  that it is late, ends Smelt's submits, and changes nothing.
- **Must run, so no turn:** a pass over several segments; another attachment kept (a store decided later counts as kept); a resolve; visibility results; layers; a render area of its own; a draw that may write memory, or an
  indirect command buffer; copies between buffers and textures over them, or moves of heap textures, that later commands count on; a pass that failed to record; passes being timed; another encoder in between.
- **Later encoders** need none of the pass's barriers: every segment ends in a barrier that orders all later commands, images are in their home layout between commands, and the acquire makes our writes visible.
- **Timestamps** lie outside: the start in the segment before (one is begun for it), the end in what follows.
- **LOAD** works here: we load what is in the target, and if we break off, Vulkan's pass gets that back first.
- After `Broken` the turn stays until the limit, so that a job still running is over before Vulkan draws. A job that outlives the limit may still write over Vulkan's picture: nothing in Vulkan can prevent that.

**In a turn the pass's buffers are read after Vulkan came**, not at the pass's end: the runtime's copies are up to date only after the commit (ui2). A turn after a pass that loads can be compared too: the copy made before the
pass (`PassRecord::before`) is ready once the turn is taken.

## What the first run and the recording say about sharing
**shimg1 [phone]:** `SMELT_SHARED_IMAGES=1` works, screenshots right (the frame rate it was compared by is mostly without the hook, see below). No image of a new kind was made after iOS had started, and fewer than 200 in all. Its log has no `smelt-shared: passes` line: the hook turned itself off
10 s in. With `SMELT_UI=0` and no turns the old executor (`SmeltOffload`) runs, which asks the vendor's compiler on the hook's own thread before it answers (479 ms a pass on average, against a limit of 500). The UI path and the turns'
probe answer at once and compile elsewhere: no `hook off` in turn1, ui9, mips2, own1 or cache1.

**turn1 [phone]:** Vulkan handed 20 passes over and took them back. The CPU saw every word of the 780x1740 target, held 5.8 ms on average, most of it our own look. Two turns ended `Failed`. The log has no reason; deduced: 18 passes reached the probe and none was "not taken", so two never
came to it, which only "the executor is busy" explains (one pass waits at most). Then nothing is encoded and nothing waits. The log now names the reason of every turn that ends neither `Untouched` nor `Drawn`.

**turn3 [phone]:** the limit holds: over after 300.2 ms, one `STOP`, iOS goes on. **turn4 [phone]:** 11 shapes equal by copies and not one turn: 5,739 passes refused as `shared-copy`. **turn5, turn6 [phone]:** 1 and 9 turns, all equal;
Vulkan waited 32 to 70 ms in turn6, 50 at the median, of it 21 for the job's memory and contexts, 17 for build and finish, 7 for reading iOS's picture to compare it.

**The recording** (`ui_census --sources`; 6,418 passes after boot that `plan` takes, without those into a mip level). A target placed in a heap is not shared either: iDroid asks for shared memory for textures of their own and IOSurfaces
alone. (Before 2026-12-23 this table counted them as shared.)
| | Passes | At a size we have words for |
|---|---|---|
| Colour 0 shared | 3,752 | 3,734 |
| Every source shared too | 164 | 149 |
| With copies of the others, those with one level read | 2,580 | 2,562 |
| With copies of every level read, too | **3,752** | **3,734** |

- What the sources that are not shared lie in: **a buffer iOS's CPU writes** (icons and glyph masks, rows of their own; nearly every pass), textures in a heap, textures of their own that no pass draws into. The first kind is written with no call that names
  the texture.
- They hardly change. Of 49,303 binds 2,727 need a copy if 32 MiB are kept: 115 for a write of the CPU's, 593 after a pass into them, the rest for the first time. 16 MiB: 3,759 copies; more than 32 MiB saves next to nothing.
  A frame that copies copies 344 KiB at the median, 1.9 MiB at the 90th percentile.
- `memoryless` and `format` cost none of these passes. `levels` as a target costs 1,677: iOS's blur chains, format 80. Rows cannot hold levels.

### Copies of the sources (`SMELT_SHARED_SOURCES=1`)
Every sampled texture that is not shared comes with a turn as a copy, ready when Smelt takes the turn. **First piece [phone, turn5 and turn6]:** 10 of 10 turns equal, three of them with levels; copied each time, and placed in the job by the CPU.

**Kept copies** (written, not yet run on the phone). iDroid keeps a copy until the texels change, so a later pass finds it and nothing is copied.
- **Every write is seen** by the memory, not by the texture's name (rt's `watch.rs`): each command's writes of buffers and images, `replaceRegion:`, zero fills, and the guest pages iDroid itself copies in at a commit, which it announces to rt chunk by
  chunk. That last one is how the CPU's writes under icons and glyph masks are seen. What counts is the order in which the submissions go, not the order of recording. A write through an address makes every copy stale.
- **What is not seen is copied each time**, counted by name: memory the host writes unannounced, a drawable, another API's memory, heap memory that two resources share, two planes, a Managed buffer's device copy.
- Whether a kept copy is right is decided as the turn's commands go to the GPU. If it is not, Smelt gets no texels, leaves the turn, and the next pass copies anew.
- **Where:** exported buffers of 4 MiB, each copy at a page, rows without gaps. So the image entry is the one of every pass drawn by copies, for all its formats, and needs no new capture. At most 48 MiB (`SMELT_SHARED_SOURCES_MB`, 8 to 256). When it is
  full, the copies used longest ago go, never one that somebody still holds; a place is not written again while it is held.
- **In Vulkan's stead** a turn is given only if every source is kept already. If not, they are copied behind the pass, and a later pass gets the turn.

**In the session** (`SMELT_UI_SESSION=1`, with `SMELT_UI_SLIM=1`): a slot maps each picture and each buffer of copies once, at one address for all jobs, and the image entry names it there. No texel passes through the job. Another memory at the address takes
its place; a slot keeps at most 48 of them and 96 MiB. A target of iOS's is mapped while its job runs, as the screen's session does with each frame, and needs a slot without a target of its own.
- **Levels** have no rows in shared memory. A copy that was kept since an earlier pass is placed once by the CPU (`uimips`) and written once into each slot that needs it, under its own number. The blur chains, which change with every pass, still go through the job.
- The log says `texel-bytes` (through the job), `texel-bytes-kept` (written into the slot), `brought` (new imports) and `pictures` (held), and `turn: sources:` for iDroid's copies.

### A signalled fence is no proof (review of 2026-12-23, A1 and A2)
The GPU drops a render that reads what is not mapped, and its fence comes all the same (shadow105; all3, submit 147). In Vulkan's stead nobody else would draw the pass.
- **Before the kick**, as the very last thing, Smelt asks once more whether the turn is still its own for long enough. If not, nothing is sent, Vulkan goes on at once, and the next job may go.
- **After the fence** the CPU looks at iOS's image. A pass that clears: marks (every 8th pixel, last row and column), put right before the kick, must all be gone; one left ends Smelt's submits. A pass that loads: one of the same places must have changed; if not
  (`shared-unchanged`), the GPU dropped the job, or the pass changes nothing there, and Vulkan draws it. A job of which only part was dropped is not seen in a loading pass. Only these 21,681 words of 780x1740 are read, not the picture: reading all of it takes
  the CPU 8 to 19 ms (turn7).
- `SMELT_UI_TURN=into` draws each shape **dry** first, and leaves Vulkan's pass out only once a dry job was equal and changed something.
- A fence whose status is an error, or a poll event that is not "readable", counts as a hang. What was never kicked ends the turn `Untouched`, whatever went wrong.
- Vulkan's pass covers the marks: rt sets a pass aside only if it renders the whole target, and narrows a render area only where every attachment loads. [src]
- **step1 [phone]:** no turn at all before a pass. iOS states the render size in 17,589 of 18,448 passes [cap], and rt took any stated size for a part of the target. Now it is a part only where it is smaller. The log says every 5 s how many passes were set
  aside, or why not.
- **A shape is proved** by an equal turn of the same shape, size, pipelines, clear colour, and texture formats and levels, in which Vulkan changed something. One DIFFERENT, by copies or in a turn, bars the shape for the process.
- **Only 10 of the 3,734 passes at a size we have words for clear their target** [cap]. So a run with clearing passes alone would most likely show nothing: loading passes are the case that counts.

### The series of 2026-12-23 [phone, library e3a358f2, de28829]
- **Before the passes, no job:** 5,430 of 12,183 passes set aside; Vulkan's restore or clear covers all 21,681 marks (none left in a later turn); the limit once, 301 ms. 11 of 20 turns failed with "the pass moves textures of a heap": too strict, see below.
- **Dry:** 174 of 174 jobs left in iOS's image what they left in our memory, each changing 177 to 1,247,950 pixels. So the CPU sees our GPU's writes there, and the mapping, the rows and the address are right.
- **In Vulkan's stead:** 5 passes drawn by us, 5 left out of Vulkan's work, no hole; then 158 dry ones, equal again. In 11 of the two runs' turns nothing changed at the places looked at (`shared-unchanged`), and Vulkan drew.
- **Passes with heap textures** whose memory another texture shares: the moves of such textures that belong to the pass now also go as Vulkan takes the pictures back, so they are not lost with it. Written, type-checked, not run.

**What a real pass costs, and what could go** (the 5 real ones; the two fastest waited 6.3 and 10.5 ms, three others also wrote a dump or checked a job against a copy). Milliseconds of the fastest:
| Step | ms | For | Without proof, with fences |
|---|---|---|---|
| copies | 0.65 | the pass's buffers, right only after the commit | stays, on the CPU, but nobody waits for it |
| build, with 0.6 of checks | 1.6 | the job's words | the same; most of it could be done before the commit |
| slot, write, bring | 0.9 | the slot, its memory, iOS's image mapped | the same |
| ask | 0.6 | is the turn still ours; 21,681 places before the job | goes |
| kick | 0.6 | the kernel | stays |
| gpu | 1.1 | the CPU waits for the fence | Vulkan's queue waits instead |
| look | 0.5 | did anything change | goes |
| ends | 0.2 to 4 | waking iDroid's submit thread | goes |

Also gone then: the copy of the whole target before a loading pass and its restore, which only a fallback needs.

**step4b [phone], `SMELT_UI_INTO=100`:** 95 passes drawn by us and left out of Vulkan's work, 5 more unchanged at the places looked at and drawn by Vulkan, 42 + 12 + 9 + 8 dry ones equal, no hole. Vulkan waited 8.9 ms at the median, 14.4 at 95 %, 26.1 at most (dry: 60.5).

### A turn without the CPU waiting (design, nothing of it is built)
Today iDroid's submit thread waits on the CPU for Smelt's word, and Smelt for its fence. What can go, one step after the other:

**Risks first.**
1. **Nobody looks any more.** A dropped job signals its fence with status 1. With the pass left out that is a hole nothing repairs. So not before the cause of the drops is cured and many passes went through with the look on. Until then only for dry turns, whose pass Vulkan draws anyway.
2. **No way back.** After Vulkan's next work is submitted, neither the last look at the turn nor the limit of 300 ms can take the image back. If our job hangs, Vulkan's queue stands with it until the kernel ends the job (one hang measured: 59 ms). Whether the fence then signals and with what status is not known.
3. **The kick can fail.** The pass may be left out only after the kick returned with a fence. Any failure before it: no semaphore, Vulkan draws.
4. **Lifetime.** iOS's image and the copies stay mapped and referenced until the fence, though the turn is over on the CPU. Today the end of the turn and the end of the job are one moment; the record must then be held by the job.
5. **Not known on this phone:** that our kick waits for a fence of *Vulkan's* (only for our own: fence2). That an imported file makes the vendor's queue wait is shown by now (vkw3, below).

**Step A: Vulkan's queue waits for our fence** (saves the wait for the GPU and the look, 1.6 ms of the fastest turn, more where the thread wakes late).
| Where | What |
|---|---|
| rt `encode_turn_before` / `Segment` | the taking-back segment gets a place for a sync file, set before `go_on` |
| rt `stage` / `submit` | as that segment is staged: import the file into a binary semaphore of its own (`release.rs::import`), and wait for it in the submit info (`Group::waits`, which already destroys it when the submission retires) |
| rt `release.rs`, `Exports::sync_file` | exist, but are built for Linux only (`cfg(target_os = "linux")`), so not in the phone's library; the extension has to be enabled there |
| reims `SharedTurn` | a new end, `Drawn` with a file: stores the file, sets the word that leaves the pass out, then lets go; an import that fails before the submit puts the pass back |
| Smelt | `uishared::into` ends the turn right after the kick with a dup of the 3D fence, and waits for the fence afterwards, for the session and for the log |

#### Step A, before the code (2026-12-24)
**What it rests on. vkw3 [phone, iOS off], by a rule fixed before the run:** six jobs of ours on their way, a Vulkan submit behind the last one's kick that copies its picture out of a dma-buf. Without our fence: both copies the old picture in every pixel, done 1.8 ms before our 3D. With it (SYNC_FD into a temporary binary
semaphore): both copies our finished picture in every pixel, the file done 755 us after our 3D (the copies take 904 alone), and right in 512 of 512 places the moment the file was done. So Vulkan's queue waits on the GPU, and its exported file is the end of its own work. One driver, one process, one submit.

**1. Our job fails after Vulkan's submit is on its way with our fence.**
| What happens | The fence | Vulkan's queue | Who draws the pass |
|---|---|---|---|
| The kick is refused, or anything before it fails | there is none | nothing was given to it: the turn ends as today | Vulkan |
| The GPU drops the job (all3) | signals in time, status 1 | goes on, right away | **nobody.** The image is as before the pass until iOS draws there again |
| The GPU hangs in it and the firmware resets it | signalled after 57.7, 59.0 and 59.6 ms in the three cases there are (u14, bisect_2, h2; that they were hangs is [inf]), with status 1 in h2, not noted for the others | stands for that long, then goes on [inf: Vulkan was not waiting in any of them] | **nobody**, or a part |
| The kernel never ends it | never | never goes on | nobody: the device is lost, as when a job of Vulkan's own does that. The 300 ms limit helps no more |

So iOS's queue cannot hang by our waiting as long as the kernel ends every job it took, and it did each time. Three rules keep it so:
- **A job whose fence Vulkan gets waits for nothing itself.** Everything before it is over: our CPU sees to that today for every job into another driver's image (`foreign`), and it stays. So nothing can wait in a circle. Step B breaks this rule and needs its own answer.
- **Only the fence of a job the kernel has already taken is given away,** never one of a job that is only laid out.
- **The first fence that is late (over 5 ms after its turn came on the GPU) or ends with an error is the end of turns in this process.** That limits the damage to one pass; it does not repair it.

*Is the context healthy at the kick?* The kernel has no answer to that which we could trust: after the hang of h2 the fence said status 1 and the device status stayed ok. So it is told by what the slot did: its last job ended in time with status 1 and was looked at and found drawn; nothing was placed, moved or mapped anew in it since
but this job's own words; no job of the session is late. A slot's first job therefore never gives its fence away, nor the first after a new program or a new picture was brought in. This keeps a *known* trouble away from Vulkan. That this very job may end with an error can never be excluded, and what Vulkan does then is unknown.

*A small run for this, iOS off, no hang made on purpose:* a fence of ours that stays open for about 60 ms while a submit of Vulkan's waits for it, to see that its queue bears that, does not call the device lost, and that later submits on this queue and another end normally. A real hang can end in a reboot (`--kick`: page fault); I would not make one.
Our own jobs do not reach that: the longest recorded ones take 3 to 5 ms, and only as many can wait at once as there are slots. A kick of ours that waits for long work of Vulkan's on another queue does, and it shows on the way whether our kick waits for a fence of Vulkan's (step B's question).
An error status cannot be made without one, so what Vulkan does with it stays unknown.

**2. Nobody can look before Vulkan goes on.** What stands in for the look:
- *Before the pass:* today's three proofs of the very pipelines (by copies, in a turn, dry), and in front of step A a fourth: at least 20 passes of the set drawn in Vulkan's stead with the look, every one changed, none dropped. The set loses it with whatever makes it lose the others.
- *After the pass, late:* Vulkan copies the image for us, once before our job and once behind our fence, in the segments that hand it over and take it back. The runtime already copies the target before a turn. We compare the two when the command buffer is over: nobody waits. Changed nothing at all: dropped. It costs two copies of the image on
  the GPU, some 0.45 ms each for a whole screen (vkw3: 904 us for two), so not for every pass: for each of a set's first 20 under step A, then one in 16, and all again after anything unusual.
- **It notices a drop, and does not mend it.** By then the picture was shown. One noticed drop ends step A in this process: turns go on as today, with the look; the pass is named, and its whole job with both copies is written down.
- *In the first runs every pass is looked at so, none is left out.* The two copies come on top of Vulkan's queue: some 0.9 ms of GPU time for a whole screen, against 0.55 of the pass itself. With two such passes in a frame that is 1.8 ms of its 16.7. So it is a price for the test runs, and one more reason for a sample later.
- *Only passes that load, at first the shapes drawn in step4d and 4e.* A dropped pass that clears would leave the old picture where a new one belongs, and the marks that show it today are written and read by the CPU, before and after: neither is possible here.
- **How much is allowed** (the coordinator, 2026-12-24): in test runs behind the switch, one missing pass in a process. The default is the user's word, asked for with numbers of several long runs, and not before none was missing in 10,000 passes.
- What it cannot see is what today's look cannot either: a pass of which only a part was drawn, and a wrong colour. That is what the comparisons before are for.

**3. Which submits must carry the semaphore.** A binary semaphore is waited for once, by one submit.
- *The same queue:* the segment that takes the image back waits for it, at all stages, and begins with the barrier that acquires the image from the other driver. Everything recorded or submitted later on this queue comes behind that barrier. So this one segment is enough, and it must be there even if nothing follows in the command buffer:
  its end is what the buffer's completion, a CPU read or a present waits for.
- *Other queues:* today nothing of any queue goes to the driver while a turn is on, because the guest orders what its queues share by the order it commits in and knows of no wait of ours. With step A the turn is over sooner than our job. So until our fence is done, the first submit of every other queue waits for a dup of the same file, too
  (one sync file may be imported many times, each dup is its own). Not only those that name the image: rt does not know at that place what a buffer reads.
- *The other direction:* our next job into or out of the same image comes after Vulkan's work on it by the next turn's own hand-over, as today.
- *What we hold:* the image, the copies the job samples and the record live until our fence is done, not until the turn ends.

**4. The switch.** `SMELT_SHARED_AHEAD=1`, off by default; without `SMELT_SHARED_TURN=instead` it is refused by name, and so is a device without the extension.
1. *Dry first.* Our job into iOS's image, the fence to Vulkan, and Vulkan's own pass behind it, which draws over it. For a dry job the late look compares whole pictures: the copy behind our fence against what the same job drew into memory of ours. So a dry run proves the order and the picture without anybody waiting.
2. *Then real ones,* first 100, with the late look on every one.
3. The log says for each: how long Vulkan's thread was held, when our fence was done, what the late look saw; and for the run how many were looked at and how many changed nothing.

**What it saves** (step4d's shape, 8.1 ms): the GPU 0.55, its read-back 0.1, the look after 1.0, the waking and the end 0.3; and the look before, 1.1, as Vulkan's copy takes its place. About 3 ms of 8. The rest is our CPU before the kick: building ahead or keeping the last job.

**Size:** the runtime's and the hook's half was written as "stepA" on 2026-12-23 against an older tree (144 new lines in the runtime, 64 in the hook; compiled, its tests passed, never run on a GPU) [src]; the other queues' waits and the late look are new.

**Step B: our kick waits for Vulkan** (saves waking us as Vulkan arrives, `comes`): the hand-over segment signals an exportable binary semaphore, its file goes to our kick as the check fence. rt can signal a binary semaphore already (`Segment::binary`, for presents). Needs the coordinator's yes and a run of its own.

**Before both: build ahead.** What does not need the commit (pictures, layout, programs, checks) while Vulkan still works; only the pass's buffers are read after it. No new risk: `ask` stays the last thing before the kick.

**A loading pass of which only a part was drawn.** Not one was seen: every dropped job left every pixel alone. An exact check from the geometry is not possible: an opaque draw may write the colour that is there. What can be had cheaply:
- *Was it dropped whole?* **The kernel's times do not tell.** A dropped job's 3D fence came 42 us after its TA fence (all3), but of 6,941 drawn passes of 780x1740 one in a hundred has less than 18 us, the least 2 (all logs to step4e, 2026-12-24) [phone].
- *Is a part missing?* A few places inside each draw's rectangle instead of a fixed grid, and a note in the log when a large draw changed none of them. It can only be a hint. How often it is wrong can be counted offline on the equal dumps that have the earlier picture.

**step4c [phone], the widgets page, `SMELT_UI_INTO=500`:** 500 of 500 drawn by us, none unchanged; Vulkan waited 5.3 ms at the median, 10.1 at 95 %, 16.3 at most.

**Passes that state a smaller render size** ("a part of the target": 2,540 in step4c). One that loads could have a turn: we load and store the whole target, and every draw's scissor is cut to the stated size, so the rest stays. One that clears could not, as Vulkan clears the part alone. For both iDroid must record the stated size, which
`PassRecord` does not have: `plan` takes the target's own. So a pass drawn by copies today may draw outside the part; none came out different so far.

**step3h [phone, heap2]: 66 of 66 dry jobs equal, "moves textures of a heap" gone, and 60 of 60 jobs by copies of one pass wrong** (178x208, `variable_blur_vert`+`glass_background_cr`, clearing, not one of the sizes that get a turn). Not the turn's fault: `Programs::add` moved that pipeline's programs from the
driver's addresses to ours, reading and writing in one map, and the two ranges overlapped. The pixel program had three pieces of our own blocks in it. Main had the same fault; the fix is 299328f.

**What a wrong program can do to iOS's picture.** A clearing pass: marks stay in the tiles where it dies, so Vulkan draws. A loading pass: the look only asks whether anything changed, so a program that dies in some tiles passes. What protects it is the proof before (by copies, in a turn, dry), with the same program. So a program must not
change after the proof [src]:
- One that is in use is not written over: rooms are given again only when no pipeline uses them, and `Programs::add` works on a map of its own.
- **Not covered:** when the program area is full, a pipeline makes room for others and is compiled and placed again when it comes back. The proof was of the earlier placing, and `equal_in_place` and `equal_dry` keep it. To do: forget the proofs when a pipeline is dropped. It was not open in the runs so far:
  steps 3 to 4c and 3h dropped none (36 to 41 pipelines each, at most 0x38000 of 0x200000 bytes of shader code) [phone].
- A compile kept on disk is used in every later run. To do: keep it only after a pass drawn with it came out equal, and forget one that was never equal after a different picture.

**Targets in heaps.** About a quarter of all passes draw into a plain BGRA8 texture that is not shared (3,108 of 12,183 in step 1). In the recording every such one-level target lies in a heap (989 of 6,418). iDroid could give a heap texture shared memory of its own, at the cost of memory. It helps only with words for
their sizes: most are not among the five of `TARGET_SIZES`.

- **Time of a make:** the log's "us a make" is a running mean. Taken apart, single makes took 0.4 to 3.8 ms, and ten in a row 8.4 ms (line 300-310): half a frame at 60 Hz, all of it at 120 Hz. It *can* cost a frame when something opens. shimg1
  opened no app, so whether it does was not seen. Hardware buffers kept for reuse by size and format would cure it.

**What "proved" means, and what it does not (2026-12-23).** A pass goes into iOS's image only if each of its very pipelines (the words as placed, `Pipes::print`) was in an equal picture by copies in which
a pixel changed inside a scissor of its own draws, and the pass, with exactly these pipelines, its size, format, clear and kinds of textures, came out equal in a turn and in a dry job, pixels changed. A pipeline that was in a
different picture is out for the whole process; dropped pipelines take all proofs with them. The limits:
- Every EQUAL is of the whole picture. A changed pixel in a pipeline's scissor may be another draw's: in the dumped passes of screen size 583 of 764 pipelines have a draw whose scissor is the whole target, so for them the rule asks
  nothing. A program that is wrong only where it is covered, or draws nothing, is not seen. The sums say how many of the proved pipelines had a pixel no other pipeline's scissor reaches: that one is certainly their own.
- It is of the data it was drawn with. Other vertices, constants or texels can take another way through the same program.
- It is of our list of placed words, which is written to the slots, not of the slots' memory.

## Where the other passes land: iOS's images that are not shared (2026-12-24, on paper; nothing built or run)
**Short answer.** These passes can leave Vulkan without sharing their images at all. Smelt draws into a buffer in rows that Vulkan exports, as today for its copies; Vulkan then copies that buffer into the level
or the heap image ("the landing"). Vulkan's render pass is gone, one copy of Vulkan's stays. Sharing the images themselves is possible for few of them and costs more. The first proof needs no iOS.
**What it is not:** one copy of Vulkan's for each pass stays. It is a step towards "no Vulkan drawing" (VULKAN-FREE-PLAN, goal 1), not towards "no Vulkan call" (goal 2): that needs iOS's images in memory of ours.
**Rules stay:** our pixels then lie in iOS's image, though Vulkan writes them there. So it needs the user's yes as every step beyond shadow does, and the switches that are off with turns (matrix, copy and shape) stay off.

Counts: [phone] the last `targets not shared` line of 12 runs; [rec] the recording run1 from frame 1245 on, read by a script of its own (`$PVRSP/landing/`); it is one older recording with all screens mixed.

### 1. Why they are not shared
`shared.rs` `unfit` asks for one level, 2D, one sample, three formats. A texture placed in a heap is never asked at all: a hardware buffer is memory of its own, and a heap texture has the heap's.
| Kind | Of all passes [phone, step3 to step4e] | What stops it |
|---|---|---|
| BGRA8 with 4 levels, the blur chain | 27 to 46 % | `levels`, and [rec] the heap: 6,978 of the 7,352 passes into BGRA8 images with levels go into heap textures |
| BGRA8 with 1 level | 16 to 28 % | [rec] the heap: 1,557 passes. The 780x1740 ones are textures of their own and are the shared ones |
| RGBA8 with 1 level | 5 to 19 % | the display's own pass, not iOS's |

- **Not known:** that the phone's home screen has them in heaps too. The logs so far give levels and format, not the memory. step3k's line `targets not shared, by memory` (`Texture::origin`) will say it.
- **What they look like** [rec]: every one is made at an offset stated by iOS (`newTextureWithDescriptor:offset:`), in 2 heaps for the chains and 7 for the others. They are short-lived: 1,466 of 1,601 chain images are drawn in one frame alone. About half of the
  heap targets (2,258 of 4,157) lie over bytes that another texture made in the same frame has as well (rough: sizes without the driver's rounding, and not a proof that both were in use at once).
- **How they are drawn** [rec]: each level once, from 0 up, always cleared; no pass states a part of the level; nothing else is stored. Of the one-level BGRA8 ones 491 of 1,557 load.
- **Which passes at home** [phone, sizes of the passes we drew]: a chain 68x72 with 34x36, 17x18, 8x9; 126x126; 178x208 and 146x208 (`glass_background_cr`); 224x336 and 224x112 with their levels.

### 2. The image itself, exported: possible, but not for heap textures
| Asked | Answer |
|---|---|
| The layout as a texture | Known: level behind level without gaps, Morton order (UICAP-NOTES section 7: 5 sizes, every texel) |
| The layout as a target | Known: 5 levels of 3 images. The end-of-tile program names the level's address, the rest is a plain target of the level's size, uncompressed. **Refused until seen:** a level that begins off a multiple of 0x800, compressed images, other formats |
| Does exporting change it | One size only, equal in all 152,880 texels. **Under three: a named refusal** |
| Hardware buffers | Not with levels: the flag is `GPU_MIPMAP_COMPLETE`, a whole chain down to 1x1, and 4 levels of 68x72 are none. The phone made none either (`q_mips`) |
| An exported ordinary image | Vulkan wants an allocation for it, so a heap texture would leave its heap. The driver backs only the pages that hold a texel; our import of such a memory has never been tried |
| The whole heap exported | Every image in it must then be made for exported memory, sampled ones too. Not known: whether the driver takes that, and whether it changes their layout. No capture |

**The price of it:** a make takes 0.6 to 1.8 ms on average [phone, `us a make`, hardware buffers]. Home has about 1.2 one-level passes and 0.6 chains a frame [phone], and [rec] most such images are new. Memory is no longer reused inside the heap. And a job of ours that hangs or comes late has already
written into iOS's image.

### 3. The landing
| Segment of iOS's command buffer | Holds | Goes |
|---|---|---|
| hand-over | **new:** the copies of the sources that are not kept; then `done` | always |
| taking back | waits for Smelt's word; the moves of heap textures the pass owes, as today | always |
| **landing (new)** | a copy from the exported buffer into the target, at its level | **only if Smelt drew** |
| the pass | Vulkan's | unless Smelt drew |

- **iOS's image is never handed to us**, so it needs no release or acquire, and no copy of what the pass loads is taken back, and a hung, late or dropped job leaves no trace in it. What `shared-unchanged` looks for can be looked for in our own buffer.
- **The heap stays as it is.** Vulkan's copy names iOS's own image; its memory, its overlaps and its layout stay the driver's business. The moves of overlapping heap textures already go with "taking back".
- **No new words for Smelt.** Small passes are drawn into our 780x1740 target in rows of 3,120 bytes already, by copies, and those pictures are proved. The landing buffer is that target: 0x52e000 bytes, and Vulkan's copy names rows of 780 texels.
  A buffer for each target and not pieces of one: Smelt refuses a target with an offset (`shared-offset`).
- **One decision.** The landing reads the same word as the pass (`left_out`), the other way round, when it is staged. That is after the wait, and the word cannot change by then.
- **The buffer changes hands by rt's own rule** [src, `handed.rs`]: every submission that uses an exported block takes it from the other driver at its head and gives it back at its end. The landing must only be noted for its own segment. In vk_wait, which has no rt, the barrier is written by hand.
- **The buffer outlives the turn.** After a turn that ran into its limit our job may still write. The buffer is given again only after our own fence.

**The sources are what blocks today** [src]. In Vulkan's stead a turn is given only if a kept copy of every source is there. A heap texture whose bytes others have too is never kept (`watch.rs`), and level n reads level n - 1, drawn just before. So a chain would never get a turn.
Two ways, one after the other:
1. The missing copies are recorded in the hand-over, ahead of `done`. Today they are refused only because they are recorded behind the pass. The place exists: what a loading pass loads is
   copied in that very segment. Each copy needs a barrier against what wrote level n - 1 just before, and its mark, so that stale texels are noticed (a7648c1598bf253e4, by reading).
2. **One turn for a run of passes.** A level that Smelt drew itself need not be copied at all: it is in our memory. [rec] For 1,346 of 1,601 chain images all passes lie next to each other in one command buffer; for 1,172 every reader of them is in it too. In all 1,741 command buffers with
   heap targets there is nothing but render passes between the first and the last of them.
   Not as the code is: rt's `must_run` allows exactly one encoder and four segments since `set_aside`, and `Turns::give` takes one pass. The word is then all or nothing: if our third job fails, the whole run goes back to Vulkan. That fits the landing, which writes nothing before the last job is known to be good.
- **Between the two:** inside a chain Smelt can read level n - 1 as its own picture in rows (`SMELT_UI_CHAIN` does so by copies). Then only the first pass needs a source of Vulkan's. Whether the GPU answers a request for level 1 or more with the only level there is, is asked by the package lodpic.

### 4. What it costs
| | |
|---|---|
| Memory | 5.2 MiB for each target that is open at once. The heap's memory is not touched |
| Copying | [rec] 614 KiB a frame at the median, 4.4 MiB at 95 %, in frames that have such BGRA8 passes. The home passes above copy 0.3 to 294 KiB each. The time is not measured |
| **Waiting** | The real price. A turn holds Vulkan for 5 to 9 ms at the median [phone, step4b to step4e]. Home has about 3.6 of these passes a frame: turn by turn that is more than a frame at 60 Hz. **So single turns are for the proof, not for use** |
| What cures it | One turn for the run (3.2), then Vulkan's queue waiting for our fence on the GPU instead of the CPU, which vkw3 showed (one run) |

### 5. First proof, iOS off: RIGHT (land1 [phone], 2026-12-24)
**All six cases as the frozen bar asked, not one texel off** (`vk_land`, package `$PVRSP/landing/run`): each of the 4 levels alone, a run of three of iOS's recorded passes with one group of four copies, and "not drawn", where Vulkan drew the level itself. Every other level kept its word each time.
- **The copies' time is not resolved.** At 396 MHz sixteen timestamps around nothing gave 24 to 122 us, 42 at the median. The 68x72 chain 51 at the median, 126x126 107, 178x208 130, 224x336 with 4 levels 168, a whole screen 226. So a chain of 68x72 costs far less than the 300 us that would have
  changed the plan; the other small sizes were above what was expected (under 40 to 100), and how much of that is the measuring cannot be told from this run.
- **Not shown: our jobs of a run right behind each other.** Their kicks were 47 to 54 ms apart, all of it the CPU's: the session waits for the job before a kick into another driver's memory (`uisession.rs`, `foreign`), and reads back a slot's whole memory after its first jobs, here in a build without
  optimisation. **A landing buffer is ours, so the wait has to go for it;** until then a run gains nothing.
- **Near the limit:** a job's 3D was done 0.6 to 4.2 ms after its kick; the limit is 5 ms.

What was asked:
Half of it has been seen: in vkw3 our GPU drew into a buffer Vulkan had exported and Vulkan copied the finished picture out of it. New is only the copy into a level.
- **`vk_wait` with one more step:** Vulkan makes a BGRA8 image with 4 levels and the usage iOS's have, fills every level with a word of its own, waits for our job, and copies its picture out of the buffer into level n. Then it copies all levels out.
- **Right if** level n is our picture in every texel, every other level still has its word, and a control run without the copy shows the word in level n too.
- **Cases:** 68x72 with 4 levels. Our jobs are iOS's own recorded passes of such a chain (68x72, 34x36, 8x9), whose Vulkan pictures we have; for level 2 a piece of 17x18 of one of them. Each level alone, then all in one group behind a run of our jobs. Then the same with the word "not
  drawn": no copy, Vulkan draws the level itself. The time of the copies alone, at chain sizes and at the clock as it is.
- It needs no export of an image and no layout. Images over the same bytes, as in iOS's heaps, are not in it: that is rt's own order, and rt's tests are the place for it.

### 6. A run of passes in one turn, and the form it should end in
| Segment | Holds | Goes |
|---|---|---|
| hand-over | the sources from outside the run that are not kept; `done` | always |
| taking back | the wait; the moves of overlapping heap textures of the whole run | always |
| landing | **all copies of the run, in the order of its passes** | if the word says drawn |
| the passes | all of the run | if it does not |

- **Smelt** draws the passes one after the other, each into a buffer of its own; a later one reads an earlier one's buffer. Kicks that follow each other take 11 to 40 us each (a7648c1598bf253e4).
- **Only a part was drawn: all or nothing.** One word for the run; one job that fails, comes late or is refused gives the whole run back to Vulkan. That is always right, for nothing was written to iOS's images before the word, and Vulkan's passes find what they would have found.
  Taking the finished beginning and letting Vulkan do the rest would be right too, if the copies keep the passes' order. It needs a word for each pass and saves work only when something fails. Not before the logs show that this happens often.
- **Why the order of the copies matters:** images of one run may lie over the same bytes of a heap. Copied in the order of their passes they leave the bytes as Vulkan's passes would. The moves of such images must go in the same order, each ahead of its copy, not all at once: to be shown with rt's own tests.
- **What ends a run:** a pass that cannot be ours, any encoder that is no render pass, an event, the end of the command buffer. rt learns only at the next encoder that the run goes on, so a run stays open until something ends it.
- **With step A** (above: our kick, and Vulkan's queue waits for our last fence on the GPU) no thread is held and nobody waits: the landing waits for our last 3D as vkw3's copies did. That is the form it should end in. Then the word must be given at the kick, before anybody knows that the
  jobs were drawn. A job the GPU drops would land an old buffer. The buffer is ours, so this can be seen afterwards and end the turns, but that one picture is wrong. So step A comes only after many runs with the look on, as its first risk says.

### 7. The first dry run, written down before its code is done (2026-12-24)
**The pass:** home's 126x126 (BGRA8, one level, not loaded, whole; `fixed_vert_lph_spc`+`fixed_frag_lph_cph`). It reads the 780x1740 screen image alone, which is shared, so no source has to be copied. Then, each in a run of its own: 34x36, then 68x72 to 8x9 as one run of four.
**What happens for each pass:** Vulkan finishes what comes before and hands the screen image over; Smelt draws into the landing buffer and waits for its fence; the word is **always "not drawn"**; Vulkan takes the image back and draws its pass; its picture is copied out behind the pass, and the
CPU compares it with the landing buffer. Nothing of ours is copied into iOS's image.
| | |
|---|---|
| How many | At most 40 turns, one pass each, at least 0.25 s apart. Before them the shape must have been EQUAL by copies, as for every turn |
| Right | Every compared pass has all 15,876 pixels equal, at least 20 of them are compared, and in at least 20 our job changed the buffer, which holds a word of its own before each job |
| Says nothing | Under 20 compared; a picture of one colour; a buffer that still holds the word (a dropped job). It is said, and is not "right" |
| Wrong | One pixel differs. No more turns in the process; the shape is barred |
| Vulkan's wait | Said, not judged. Expected 5 to 10 ms, as the turns before |

**If our picture comes later than 5 ms after the kick** (or 20 ms in all): it counts as a hang, as for every job of ours. No more submits in this process. The turn ends at once, and Vulkan draws its pass. It need not wait for the limit of 300 ms as with iOS's images: our late job writes into a buffer of
ours, which is then never used again. iOS shows Vulkan's picture either way. The run is over, and the user is told before another one.
**The same if nothing comes at all:** the limit of 300 ms ends the turn, with the same result.

**Run (land2 [phone], 2026-12-24 16:01): it says nothing, for reason 1 of its bar.** 147,535 passes were set aside for a landing and none got a buffer: "a landing buffer whose memory is not as long as asked". Asked 0x52e000, the driver made 0x530000; asked 0xa5b000, 0xa60000. Five sizes over all logs (0x400000, 0x410000, 0x530000 come as asked) fit a multiple of 64 KiB, or of 32. vk_land never met it, for it takes the length from the memory itself. The rest of the run is clean: 63 of 63 compared pictures EQUAL (12 with depth, 2 with ASTC), 101 turns beside, nothing different, no hang. Cure: iDroid asks for a multiple of 64 KiB (`landing/diff-b3`), and our job's target gets that length before its own memory is placed behind it (uishared.rs).

**Run (land3 [phone], 2026-12-25 01:44): again no landing, now for reason 4.** The length is right: "not as long as asked" 0 times, 181,725 passes set aside for a landing. Smelt never asked for one. The proof by copies came (submit 38, 126x126, EQUAL, all 15,876 pixels written), and from there on each pass of that size was refused as `turn-undefined`, 9,128 times: its load action is DontCare, always (455 of 455 recorded in all logs), and `wanted_landing` and `land` refuse a pass that neither loads nor clears. **So this size could never land, and the choice was mine:** the line above says "not loaded", and I took that for "cleared". The rest of the run is clean: 78 of 78 compared pictures EQUAL, 17 of them with depth; no fault.

*What Metal's rule allows:* a pixel such a pass does not draw is undefined, so any value is right there. What it does not make right is a picture of another app's, left in the buffer from the landing before. So: a landing of such a pass only where a picture by copies has shown that it writes every pixel, or into a buffer cleared first. Sizes that iOS clears (all logs): 178x208 689 times, 68x72 567, 34x36 373, 224x336 249; most of them read a level or an RGBA16F picture that is not shared and was drawn just before, so they need `SMELT_SHARED_FRESH=1` too.

**The next sizes, by counting** (`pvr/sh/landsizes.py fresh2`; the runs with landings leave the passes they set aside out of that list, so fresh2, the same way without landings, is the count; 24 of 412 kinds are named, 89 % of the passes). Of 132,821 passes that load nothing, into BGRA8 images that are neither shared nor drawables: 84 % cleared, 10 % DontCare, 6 % of a size we never submitted (16x7).
| size | passes | load | reads (by our dumps; for the levels of 512x224 and 104x32 inferred from the 68x72 chain) |
|---|---|---|---|
| 178x208 | 9,686 | cleared | the chain of 68x72, drawn just before |
| 126x126 | 9,629 | DontCare | the 780x1740 screen alone, which is shared |
| the levels of 512x224, 6 of them | 7,806 each | cleared | the level before, or an RGBA16F picture |
| the levels of 68x72, 4 of them | about 9,100 each | cleared | the same; level 0 a 42x46 of RGBA16F or BGRA8 |
| the levels of 104x32, 3 of them | about 8,800 each | cleared | the same |
| 164x164 | 3,494 | DontCare | not dumped; its neighbour 174x174, with the same programs, the screen alone |
**So the two that read nothing but the shared screen are the two that say DontCare.** Every cleared one reads something Vulkan drew just before it and needs a copy ahead (`SMELT_SHARED_FRESH=1`). Order: 126x126, 164x164, then 68x72 with fresh copies.

*The coordinator's form for DontCare:* for a landing the target is drawn as one that clears to zero. iDroid's half needs nothing for it, by reading: `lands` asks for "not loaded", the record tells Smelt the load action, a landing takes the level from undefined and covers all of it, and passes that render a part are refused. One thing for the compare: a pixel the pass leaves out is anything in Vulkan's picture and zero in ours.

### 8. What step3k says (2026-12-24 [phone]: home, then Settings; 312,644 passes)
**All of it is in heaps, as the recording had it:** of 234,149 passes into targets that are not shared 218,677 (93 %) lie in heaps, 154,135 of them (66 %) in bytes that other textures have too. The display's own (15,452) are the rest.
| Settings, from its first chain of 6 levels on (13,468 frames, 21.6 passes each) | Passes a frame | Of all passes |
|---|---|---|
| 6 levels: 512x224, 256x112, 128x56, 64x28, 32x14, 16x7 | 5.8 (0.97 chains) | 27 % |
| 4 levels: 68x72, 34x36, 17x18, 8x9 | 3.8 (0.94 chains) | 17 % |
| 3 levels: 104x32, 52x16, 26x8 | 2.8 (0.94 chains) | 13 % |
| 1 level: 178x208 and 126x126 (0.9 a frame each), then 164x164 | 2.9 | 13 % |

24 of 371 kinds are 92 % of these passes. A landing for each would copy 0.8 MiB a frame.

**How long the rows are the log does not say.** [rec] Settings in run1, 541 command buffers with that chain. The most frequent one (145 times) is, between two events:
`screen, loads | 390x102 RGBA16F, loads | the 6 of 512x224 | 390x102 RGBA16F, loads | screen, loads | 92x20 RGBA16F, loads | the 3 of 104x32 | screen, loads`
- So a row of our landings is 6, then 3: **two holds or more a command buffer, with passes between them that are no landings.** Some command buffers end in the middle of a chain.
- **One turn for a chain is therefore not enough in Settings.** Its about 15 landings a frame would be some 6 holds of 8.1 ms on average (step3k), 50 ms a frame. What fits is one turn for the whole row from event to event. It needs, beside the landings: the screen's passes in the same turn (shared targets, known),
  and RGBA16F passes that load, as landings (what they load is copied into the landing buffer ahead). [rec] In all 1,741 command buffers with heap targets nothing but render passes lies between the first and the last of them.
- **The line that would say it on the phone:** `turn: rows: ...`, a count in the hook of the passes between two encoders or events that end a row, by length and by what the passes land in. To be added with the diff.

**Does the landing depend on the number of levels or on the size?** No, by construction: a landing names one level and that level's sides, and Vulkan places the texels. Nothing in it counts levels or knows the layout. land1 had levels down to 72 texels; the smallest here has 112, though with a side of 7.
**But one thing here was not in land1:** two thirds of these images share their bytes with others, and land1's had memory of its own. rt's order for it is tested on the Mac's driver alone. So a second small proof: 512x224 with 6 levels and other images over the same bytes, landed in one group. **It ran on 2026-12-24 (over1) and is right:** two rounds of three groups, no wrong texel on any level of what was landed last, no byte changed outside the images of a group. It took each image whole from undefined right ahead of its first copy, which is the move rt owes such an image; it did not have rt's second one, of each level by itself, which land1 had.

**Where a command buffer ends inside a chain** [rec: 255 of 1,601 chain images are drawn by more than one command buffer] the turn ends there and the next begins. That costs one more hold, and one more copy: the first pass of the next row reads the level before it, which our memory has but iOS's image
got only by the landing. So either Smelt keeps that buffer for the next row, or the chain is copied once more ahead of the turn: 0.6 MiB for 512x224 with 6 levels. Kept is right only if nobody wrote the image between the two, which the hook knows only for images whose bytes are nobody else's.
So first the copy.

### 9. In this order
Each piece goes in alone, behind a switch, off by default.
| | What | It shows |
|---|---|---|
| **A** | The line `turn: rows:` (how long the rows are, their order, what ends them), and `SMELT_SHARED_FRESH=1`: sources are copied right before the turn, in the hand-over's segment, where no kept copy can be relied on. In step3k 1,470 of 1,752 turns were given back because a source had been drawn anew | whether the recording's order holds on the phone; turns in Settings at all |
| **B** | `SMELT_LANDING=dry` for single passes: 126x126, then one level of a chain (section 7) | our picture in the buffer is Vulkan's, in a turn |
| **C** | The row from event to event: the screen's passes, the chains and the small RGBA16F passes in one turn, all or nothing, dry | the hold for a row against its budget |
| then | The landing itself, for what was equal dry; then step A of the section above, without anybody waiting | |

**Not covered:** format 542, targets over 780x1740 (4 passes [rec]), a row with a pass that cannot be ours: it is Vulkan's, whole.

### 10. The row on paper, by the recording: expected before it was counted (2026-12-24)
**What is counted.** In run1, the command buffers with the chain of 512x224 from frame 1245 on (Settings, 541). A row: the render passes between two events, encoders of another kind, or a command buffer's ends. *Taken whole:* the planner a run uses (`ui_census`, `uilive::plan`)
says yes to every pass of the row, wherever it lands. *Not seen here:* what only the phone's compile tells, the changed sources, and Vulkan's own time.

**What a row costs our CPU** is a sum over its passes, by their number of draws, of times measured on the phone in turns and jobs by copies (steps `copies` to `kick`, without looks and compares, which are the test's). *Today:* every pass made anew. *Kept:* a pass that one of the last 32 shapes
has is patched (Mac: 1/10 of making and checking), its buffers lie in place and are cleaned; every other pass is made as today. What a turn costs once (the ask, the wait, the first kick) is counted once a row.

**Expected:**
1. A row has 12 to 16 passes; a command buffer has 1.1 to 1.5 rows.
2. Whole with today's limit of 1,000 triangles: **10 to 25 %** of the rows. The one large pass of the screen breaks most of them (step3k: 13,674 passes refused for it in 13,468 frames). With 4,000 triangles: 75 to 90 %.
3. After the triangles the passes break rows that have no push block of the known kind, then format 542.
4. CPU a row today: 20 to 40 ms on a warm thread. Kept: 3 to 7 ms.
5. So today's making is out for 120 pictures by a factor of about 4. Kept jobs come near 8.3 ms and leave little beside them; whether they fit depends on the large passes, which are the ones that are not kept (63 % of the draws are).
**What would change the plan:** under 60 % whole with 4,000 triangles: then rows with a hole in them (a pass of Vulkan's between two turns) are needed first. Kept above 8.3 ms a row: then Settings at 120 is out with one thread, and the making has to begin ahead of the turn or on a second thread.

**Counted, the same day** (`pvr/sh/rows.py` over `ui_census --rows`; 512 command buffers of Settings, 5,839 passes; the costs' lines `landing/row/cost.py`, `turns.py`):
| | expected | counted |
|---|---|---|
| passes in a row | 12 to 16 | 11 (median), 21 at most |
| rows a command buffer | 1.1 to 1.5 | 1.00: nothing ever breaks into one |
| whole with 1,000 triangles | 10 to 25 % | **30 %** (155 of 512) |
| whole with 4,000 triangles | 75 to 90 % | **100 %** (512 of 512). In all of the UI part 93.8 %; what breaks the rest is depth with stencil, 542, 554 and 550 as targets |
| what else breaks a Settings row | the push block, 542 | nothing |
| CPU a row as step3k ran | 20 to 40 ms | 22 ms (90 %: 32); with a7648c1598bf253e4's short copies 13 (18) |
| CPU a row with kept jobs | 3 to 7 ms | **4.6 ms** (90 %: 8.3); thread kept warm as well, supposed: 4.1 (5.8) |

**Wrong in the expectation:** the push block breaks nothing. The census said it of 511 of the 512 rows, but that is the Mac's device profile (128 bytes of push constants, few formats). The phone drew 103 passes of iOS's blur into RGBA16F in kinds1, every one EQUAL, 31 of them of the very size this row has.

**Read from it:**
1. **The row can be taken whole.** One limit stands in the way, 1,000 triangles, and it is our own: 357 rows have one pass of 2,000 to 3,238 triangles, none has more. In shadow such passes were EQUAL up to 4,000 (tria1 to tria3, kinds1); in iOS's image or a landing row none was tried. So the plan stays: no rows with holes. **Decided 2026-12-24, in the afternoon, as the coordinator passed it on:** the user wants the limit raised for iOS's own image too, so SMELT_UI_INTO_TRIANGLES may be 4,000 with `into`, after a dry run whose DRY lines for passes of 1,000 to 4,000 triangles are all EQUAL. The first run with SMELT_SHARED_FRESH=1 keeps step3k's limit.
2. **Today's making is out,** as expected, by a factor of 1.5 to 3 a row, and a picture has about two such rows (step3k: 21.6 passes a picture).
3. **Kept jobs come to the edge and not under it.** Two rows of 4.6 ms are 9.2 of the 8.3 ms a picture has, on one thread, with a thread that sleeps between; warm, supposed, 8.2. Nothing would be left for the rest. Kept jobs alone do not make 120 in Settings.
4. **What is left is one pass.** Kept shapes have 95 % of the passes and 51 % of the draws. The 5 % that are made anew take 44 % of the time: the screen's large pass, 80 draws and more, some 4 ms each. Three quarters of all passes have one draw and cost, kept, under 0.3 ms. So the next thing worth building for the pace is that pass made
quicker, or made before the turn begins, not the small ones.

**What the figures rest on:** the costs are medians of jobs by copies and of turns on the phone, by draws, on a thread that mostly had slept; patching is a ratio measured on the Mac (1/10), buffers in place are supposed; the share of kept shapes is of the calls alone. The GPU's own time is not in here, nor what a changed source costs. One recording, of 2026-12-17.

**The row on more threads, and begun at the commit: expected before it was counted (2026-12-24).** The coordinator's two questions; paper alone, no code.

*(a) Can the passes of a row be made at once?* By reading the code:
- **Making is free of the others:** `uipass::build` takes the base, the pipelines and the pass by shared reference and gives a job of its own. Checking the same.
- **A kept job is not:** `Kept::patch` changes its template in place, and a chain's levels are passes of one shape, one behind the other. So each thread needs templates of its own, or a shape's passes stay with one thread.
- **Shared, and to be written by one alone:** the session (which slot, `lay`, `kick`), the pipelines' table when a pass brings a new pipeline (`Pipes::add` places programs in the GPU's memory), the kept copies of sources and the buffers' pages, which are caches of one thread today. A pass that needs a new pipeline breaks the row anyway.
- **In order:** the kicks, by one thread, for a later pass samples what an earlier one drew, and the GPU runs them in the order they come. What a job *is* does not depend on that order: it names addresses. So a slot's address has to be given to each pass before the making begins, in the row's order, by one thread.

*(b) What is not final at the commit?*
- Final: the calls, the buffers' bytes (Metal's rule: the CPU leaves them alone from the commit until the command buffer completed), pipelines, samplers, sizes, addresses of textures in place.
- Not final, and of no matter to the making: the texels of any texture, for the job names their address alone. Whether a kept copy of a source is stale: known only with the signal; it decides whether the row is kicked, not what it is.
- Not final and it matters: which copy a source is read from, if it is copied ahead of the turn. Its place is chosen as the turn is encoded, before the commit, so it is known by then.
- Before the commit, at a pass's end, the bytes may still change: no earlier than the commit.
So all of a row can be made between its commit and Vulkan's signal; what is left after the signal is the ask, the first kick and the kicks.

*How it is counted:* each pass costs what it cost above (kept, buffers in place). Makers take the passes by their cost, the largest first. One thread kicks in the row's order, 35 us each, a pass no sooner than it is made; the ask, the wait and the first kick (1.1 ms in all) stand before the first. Waking a second or third thread: 50 us each, supposed.
Begun at the commit: the makers have the time the signal takes after it, 1,958 us (`comes`, median of step3k), ahead.

| a row, ms: median (90 %) | expected |
|---|---|
| 1 thread | 4.6 (8.3), as above |
| 2 threads | 3.3 (5.6) |
| 3 threads | 3.1 (5.4): the large pass of 4.2 ms cannot be split, so the third hardly helps |
| 1 thread, begun at the commit | 2.8 (6.4) |
| 2 threads, begun at the commit | 1.8 (3.7) |

**What would decide:** if two threads bring less than a fifth, they are not worth their locks, and beginning early is all. If a row begun at the commit on one thread stays under 4 ms for 9 of 10 rows, threads are not needed for the first step.

**Counted, the same day** (`pvr/sh/rowthreads.py`; it stops if a count with more threads comes out worse than one with fewer). From Vulkan's signal to the last kick of a row, ms, median (90 %):
| | begun at the signal | expected | begun at the commit | expected |
|---|---|---|---|---|
| everything on one thread | 4.6 (8.3) | 4.6 (8.3) | **2.6 (6.3)** | 2.8 (6.4) |
| two threads: one patches the kept passes, asks and kicks, the other makes the rest | 4.6 (5.3) | 3.3 (5.6) | **2.6 (3.3)** | 1.8 (3.7) |
| two makers beside a thread that kicks | 1.8 (5.2) | | 1.6 (3.3) | |
| three makers beside a thread that kicks | 1.6 (5.2) | 3.1 (5.4) | 1.6 (3.3) | |

The expectation did not say whether the thread that kicks is one of those counted, so for two and three threads it can be held against either line. 211 of the 512 rows have a large pass that no kept shape has; for them alone, begun at the commit: 6.3 (6.8) on one thread, 3.3 (3.4) on two.

**What the hold does not say: the work.** To begin early shortens what iOS waits, not what a thread has to do. A picture of Settings is 1.9 such rows:
| work for a picture, ms, mean | one thread | the thread with the kept passes and the kicks | the other |
|---|---|---|---|
| all rows | **10.2** | 6.7 | 3.5 |
| rows with such a large pass alone | 14.4 | 6.2 | **8.2** |

**Read from it:**
1. **One thread is not enough for 120 in Settings, whenever it begins:** 10.2 ms of work do not fit into 8.3. I had written "if a row begun at the commit stays under 4 ms for 9 of 10 rows, threads are not needed for the first step". It does not (6.3), and by the work it would not have been enough if it had.
2. **Two threads fit, with this split:** all kept passes and the kicks on one, everything that is made anew on the other. No template is needed twice, since kept passes never leave their thread. A third thread takes 1 ms off the median row (2.6 to 1.6) and nothing off those with a large pass (3.3).
3. **Where every row has a new large pass the second thread is full** (8.2 of 8.3). So that pass must also become cheaper: made with SMELT_UI_FAST (40 % less on the Mac), or its runs of draws kept.
4. **Begin at the commit.** It costs no thread and takes 2 ms off every hold.

**In which order:** the kept job in the live way first (one thread, at the signal); then the making moved to the commit; then the second thread for what is not kept.
**Not in it:** the wait for a slot, two threads slowing each other down (memory, clock, small cores), the GPU's time. The lead of 1,958 us is a median of turns behind Vulkan's passes; where Smelt draws whole rows the wait is for our own GPU work instead.

**The large passes, a question of the coordinator's: how many have a row of draws that did not change? Expected before it was counted (2026-12-24).** So far a kept shape had to have the same counts of indices and instances; `Kept::patch` lets them change. Of the 211 large passes in Settings that no kept shape had, by the looser rule: **a third** kept, for iOS draws
the same list while it scrolls and only the glyphs' counts differ; of the rest most have a draw put in or taken out. With SMELT_UI_FAST (making and checking 40 % less, Mac) and that third: the second thread's work where every row has a new large pass falls from 8.2 to about 4 ms, one thread's for all rows from 10.2 to about 8.5.

**Counted** (`landing/row/rowskept2.py`, `large.py`): the 512 rows have 357 large passes (over 40 draws, 135 at the median).
| kept by which rule | of 357 |
|---|---|
| strict, as counted above | 146 |
| as `Kept::patch` takes it: counts of indices and instances may change | 158 |
| the same pipelines and number of draws, whatever else changed | 182 |

**Wrong again: not a third of the 211 but 12.** What changes is the list itself: only 161 have as many draws as the large pass before; 175 have 1 to 5 more or fewer, 20 differ by more.

| work for a picture, ms, mean | one thread | the thread with the kept passes and the kicks | the other | the other, where every row has a new large pass |
|---|---|---|---|---|
| as counted above | 10.2 | 6.7 | 3.5 | 8.2 |
| with SMELT_UI_FAST (40 % off making and checking, Mac) | 9.0 | 6.7 | 2.3 | **5.4** |
| kept as the patch takes it | 10.0 | 6.7 | 3.3 | 7.7 |
| both | 8.9 | 6.7 | 2.2 | 5.0 |

**Read from it:** FAST is what helps the second thread, and it exists: 5.4 of 8.3 ms leaves room. The looser rule brings next to nothing. One thread stays over 8.3 ms with both. Half of the large passes are the one before but for a few draws; that is where more could be won, but laying such a row anew in a kept job was measured and gained nothing (a7648c1598bf253e4,
"Runs of draws"), so it would take keeping the runs themselves, which nobody has built. Now the thread with the kept passes is the fuller one: 6.7 ms, of it 2.1 the ask, the wait and the first kick of each row.

**What may still change at the commit, corrected** (a7648c1598bf253e4, by reading; the figures from run1's UI part, `landing/row/final.py`, 3,906 command buffers with render passes). "Buffers' bytes are final" above was too simple:
- Not while the GPU itself writes one. rt does not know that for a single buffer. Coarsely: while a command buffer with a compute encoder, a blit into a buffer or a draw that writes memory is under way. 9 have a compute encoder of their own, none a blit; how often one is still under way at a later commit is not counted.
- Not while the command buffer waits for an event the CPU may signal: until then the app may write. 1,449 wait for an event, 43 (1.1 %) for a value that is not there yet at their commit.
In both cases, and in doubt, the passes are made at the signal as today. Programs may also be moved between the making and the kick (`make_room`), so their stamp is looked at again.
**Who:** the making at the commit and the second thread are a7648c1598bf253e4's, after the kept job; the call from iDroid's hook at the commit, with a word whether the bytes are final, is this branch's, after diff B.

### 11. Before a landing that is not dry: what must be closed (2026-12-24)
`SMELT_LANDING=dry` stays the only value the code takes until every line here is done, a dry run on the phone was read, and the user has said yes.
1. **The withdrawal.** The landing's segment was submitted, the passes' is withdrawn for want of memory: rt records the passes' moves in their stead, from undefined, over the landed picture. Must not happen for a run whose landing went (`only_drawn`). Dry it does no harm. (a7648c1598bf253e4, second reading of diff B)
2. **rt's own tests of heaps: closed for iDroid's tree at 319dbb9** (heap9 [phone], 2026-12-25; expected so in its pred.txt). All seven ok on the phone's driver: two images over the same bytes hold what the later write left, in one command buffer, in the next, on another queue, for arrays, run after run. That tree has the changed order of the moves, but not diff C, which gathers the commits' flushes; no layers looked on. It shows rt's order alone, not a landing into such an image.
   Beside them: `no_attachment` ok; `storage_element` red, by reading because the test expects too much: over a Shared block this driver's linear image lacks a feature (`LinearFeatures`), and once the test refuses the extended image as well, iDroid names the missing image first (`Linear`). Both mean the same counted copy, the write landed, and no landing goes that way.
3. **HOLE:** a pass whose draws were kept from Vulkan and that got no turn.
4. **rt's own order on the phone:** the whole image from undefined, then each level from undefined and its copy. over1 showed the first with whole images over memory that others had written, land1 the second level by level (each right); the two together, as rt does them, only the first dry and then real landings show. A run of vk_land for it alone would say little more. (Corrected: it said here that over1 had no such move.)
5. **A pass that loads:** rt takes one into a run, and only the hook keeps it out. When loading passes land, the buffer must hold what they load, or rt refuses.
6. **After `Broken`** Smelt compares nothing (a846dece5ad5ac379: done, not run yet).
**The GPU's side:** at 396 MHz a job cut to 8x9 costs 185 us in a row, one of 224x112 324; the full size 395 (`sizes`). A chain of six, cut, is 1.1 to 1.9 ms against the vendor's 1.4. So landing whole rows is for the order of things, not for the GPU's time.
**The landing's rows** are the full 780 for the first dry run. After it a846dece5ad5ac379 takes rows of the pass's own width as well, width times bytes a pixel rounded up to 128, for the sizes that were captured first.

### 12. fresh2 [phone]: the kept copies' cure costs nothing, and the wait is not theirs (2026-12-24)
**Good by its frozen bar** (`landing/next-run/BAR.txt`): 270 of 270 DRY pictures EQUAL (home 161, Settings 109), 49 of them with more than 60 draws, 1 of 275 turns lost to a source (fresh1: 132 of 288). As the bar said beforehand, this does not show that the cure was needed in this run: tri4dry lost none with the old rule.

**`comes`, 6.7 ms with copies ahead against 1.9 without, is not the copies.** It goes with the pass (`landing/next-run/comes.py`):
| draws of the pass | with copies ahead | without | tri4dry, which copies nothing ahead |
|---|---|---|---|
| 0 to 10 | 7.0 ms (113 turns) | 5.9 (10) | 6.7 (129) |
| 11 to 29 | 6.7 (6) | 1.7 (75) | 1.6 (64) |
| 61 and more | none | 4.0 (52) | 2.9 (54) |
The copies are asked for by the small passes, and those wait as long without any. Nor does it grow with the bytes: 6.4 ms up to 33 KiB, 6.7 for 100 to 400. The one row that says otherwise has 6 turns. Supposed, not measured: the small passes stand late in a long row, and the turn waits for all that Vulkan draws ahead of it. The whole row in one turn takes that wait once.

**Flushes and invalidates: 0.39 to 0.60 ms of CPU a picture** (three minutes of the run, 854, 2,519 and 3,073 pictures; 3.8 to 5.2 flushes of 2 to 3 MB each), not the 3 ms that were feared. Bytes: 48 % for commands that reach a buffer, 29 % for events, 23 % at retirement. A dry run shows fewer pictures than a free one; work that comes once a picture is right in these figures, work that comes by time is too high.

**Rows are longer than the recording's:** it had 21 passes at most; here 24 passes 982 times, 26 377 times, 31 280 times: both chains, the one of 512x224 and the one of 68x72, in one command buffer (996 times the same order).

### 13. The landing's rows: 780 pixels or the pass's own, on paper (2026-12-25)
**What it costs today.** Our job for a landing is the one of a shadow run: a target of 780x1740 in rows of 780, with the pass in its corner. It clears and stores all 1,375 tiles, whatever the pass's size.

| pass (BGRA8) | tiles: today, own | bytes our end-of-tile program writes: today | own rows (width x 4 up to 128) | own bytes | memory asked in steps of 64 KiB |
|---|---|---|---|---|---|
| 512x224 | 1,375, 112 | 5,428,800 | 2,048 | 458,752 | 448 KiB |
| 178x208 | 1,375, 42 | the same | 768 | 159,744 | 192 |
| 164x164 | 1,375, 36 | the same | 768 | 125,952 | 128 |
| 256x112 | 1,375, 32 | the same | 1,024 | 114,688 | 128 |
| 126x126 | 1,375, 16 | the same | 512 | 64,512 | 64 |
| 68x72 | 1,375, 9 | the same | 384 | 27,648 | 64 |
| 104x32 | 1,375, 4 | the same | 512 | 16,384 | 64 |
| 8x9 | 1,375, 1 | the same | 128 | 1,152 | 64 |

**A picture of Settings** (step3k's rates, section 8: 14.5 such landings): 78.7 MB written today, 0.89 MB with own rows; 19,900 tiles against 235. RGBA16F is twice the bytes.
**The GPU's time** [phone, `sizes`, 396 MHz]: 8x9 into the full target 395 us, into its own 185. So 210 us a landing are the size alone: 3.0 ms a picture of Settings at 396 MHz, 1.1 at 1,094 if it scales with the clock (not measured). What is left, 185 for 8x9
and 324 for 224x112, is still more than the vendor's 60 to 80: own rows take the waste away, not the floor.
**Vulkan's copy:** the same 0.86 MB of texels either way, for it copies the pass's pixels alone. With rows of 3,120 bytes they lie spread: 126x126 over 96 pages of 4 KiB, with its own over 16. What that is in time no run says (land1: 107 us for 126x126, 42 of them the measuring).
**The CPU, in dry runs only:** each landing is filled before the job and read after it, whole: 5.4 MB twice, against 64 KB twice.

**What my half needs** (behind the feature, `uishared.rs`):
1. `Buffer::target` takes two kinds of rows and tells them apart by `bytes_per_row`: the full target's, as now, or the pass's own, width times bytes a pixel rounded up to 128, where these are shorter (not for widths of 769 to 780: 3,200 bytes against 3,120, and 1,740 of them do not fit into the full target's memory). The target is then as large as the pass (`Desc::with_rows`). These are the jobs `into` makes for iOS's own images, and
   `sizes` drew two of them (8x9, 224x112) right on the phone. Any other length stays refused by name.
2. The list of captured sizes does not hold for landings: a landing is dry until it was equal, so a new size is asked of the phone and not claimed. In iOS's own images the list stays.
3. **A session's slot belongs to a target's length, and a new slot costs 12.5 ms of the CPU at the median** (191 slots of land3, land4 and kinds1). So lengths must be few. The other thing that moves with the size is one buffer the vendor allocates for sides over 128 and no command names
   (`size::extra_size`): for sides up to 128 there is none.
**What iDroid's half needs:** `bytes_per_row` by the rule above for the size of the pass's level, `rows` its height, and **lengths of few classes**: 64 KiB holds 12 of the 16 sizes of Settings, 512 KiB the other four, and today's two for anything larger. `memory.size` may be longer than the rows need; my half takes
the memory's own length. Its copy into the texture goes by `bytes_per_row` already. `LANDINGS_MOST` (3) would have to hold for each class.
**What the reading side needs: nothing** (a7648c1598bf253e4): `Picture::row` and `Span::row` bear any row, so a later pass of a row can sample such a buffer.

**Expected, before any run:** a landing of 126x126 with its own rows is equal in every pixel, and its 3D ends some 200 us earlier at 396 MHz than with full rows. **It is not worth it if** the difference is under 60 us in a row of landings, for the slots then cost more care than they save.
**Order:** first land5 (full rows) must be right. Then the same 126x126 with own rows, dry, as a run of its own. Then the sizes of the chains.

**land5 was right** (2026-12-25): 40 of 40 landings of 126x126 EQUAL, with full rows.

**A source copied ahead in the turn is looked for after the wait.** land68 (68x72, `SMELT_SHARED_FRESH=1`) landed nothing: 560 times "0 bytes of a 42x46 texture". `uishared::land` had asked before the wait which sources can be mapped, and such a copy
is ready only with the turn; afterwards its texels were left out as mapped. The turns into iOS's images always waited first. What refuses a pass by its sources is asked when the turn is, in `wanted_landing`, so nothing is found out later than before.

### 14. The whole row in one turn: our side (2026-12-25; of all this only the first step is written: `uishared/row.rs`, `uilive/row.rs`, off, not on the phone)
**Decided by the run `row`** [phone, iOS off, 2026-12-25 01:55]: 198 of 198 pictures right, eleven connections taken; a job costs 749 us (661 to 1,173) when each waits for the one before on the CPU, 355 (345 to 388) when all are kicked together: 0.47, the bar was 0.50. So it is built. iDroid's half (one word for a run of passes, `encode_landing_before`) is there for landings alone.

**What the row's time is made of** (the same log, `$PVRSP/hybrid/sources/rowlog.py`, medians of eight rows): some 3.9 ms from the return of the first call to the last 3D's end; 3.0 of it 3Ds, 0.6 the first job's TA, and **0.39 in which no 3D ran because the next TA was not over.** Calls after the first take 25 us; the first takes 2.3 to 4.0 ms with the GPU asleep and is not in the row's time.
- *So what `hCheckFence3D` can win is at most those 0.39 ms, a tenth of a row,* and for a risk no other step has: a waiting job whose TA needs its partial render locks up with the one it waits for. Not now. It is taken up again when a row in iOS misses its budget by less than that.

**What Settings' rows need, counted in run1** (512 rows, the chain of 512x224, frame 1245 on; `$PVRSP/hybrid/sources/rowneeds.py`; median, 90 %, most):
| in a row | | |
|---|---|---|
| passes | 11 (16, 21) | |
| into shared pictures / into heap textures, which land | 2 (3, 5) / 9 (13, 16) | |
| passes that must wait for an earlier one of the row | 10 (15, 19) | nearly all: a row is a chain, not a heap of loose jobs |
| how far back the oldest one waited for lies | 8 (9, 13) places | |
| passes that draw where an earlier one of the row read | 5 (8, 9) | this order must be kept too, not only write before read |
| textures of the row's own that its passes read | 10 (15, 19) | these need no copy of Vulkan's |
| landings that load what the row did not draw | 2 (3, 3) | copied ahead into the landing buffer |
| shared pictures loaded before the row drew there | 1 (1, 1) | see 1 below |
| rows in which a pass has several levels bound that the row drew | 476 of 512; 394 can read them all | see 2 below |

**Two things that are more than "kick them together":**
1. **All or nothing does not hold by itself for the screen.** A landing leaves no trace before the word, but the screen's passes are drawn straight into iOS's picture. If the eighth job fails after the first one drew there, Vulkan would draw a loading pass over our picture: wrong. So the hand-over must copy what the first loading pass finds, and the segment `restore` puts it
   back when the word is not "drawn". That form exists for one pass (`encode_turn_before`) and is needed once a row: never more than one such picture. The row's turn is both forms in one, which is aac's to say.
2. **A chain read with several levels bound.** Counted by program (`rowreaders.py`, the programs' own code, the 21 samplers iOS made in run1):
   | program | rows of 512 | what it can sample of the row's chain |
   |---|---|---|
   | `variable_blur_downsample_frag_lph`, inside the chain | 501 | one level, named in its data: the one before. One picture in rows is enough (lodpic2 [phone]) |
   | `fixed_frag_lph_cph` | 388 | by the sampler iOS binds, and none of the 21 blends or chooses levels (`mipFilter` none): level 0 alone |
   | `variable_blur_frag_lph` | 394 | levels it reckons for each pixel from a mask, the logarithm and the number of levels: any of them |
   | `glass_background_cr_lph` | 304 | the same, from its data and the width: any of them |

   So **394 of the 512 rows** (77 %) have a reader that needs the whole chain at once, and no smaller answer than that was found. The vendor's layout of levels is known as a texture, and as a target for 5 levels of 3 images, not for a level that begins off a multiple of 0x800. So, without a guess: such a reader begins a second group in the same turn. The CPU waits once for the levels,
   places them as it does today (`uimips::place`), and goes on. Price: one gap, 250 us and more by `plug`. Levels drawn straight into one image of ours are a later step, for the sizes that were captured. The first step below has no such reader.

**What the session must learn**
| | today | for a row |
|---|---|---|
| Address spaces | 3, at most 6; a slot's memory is written only when its job is done | one for each pass under way. All laid before the first kick needs 11 to 21; 6 in turns would do only while the CPU lays a job faster than the GPU draws the five ahead of it, and five small passes are 0.3 ms |
| Making one | 7 to 12 ms (medians of four runs) | never inside a turn: made while nothing waits, or the row is refused (`row-slots`) |
| A new program | the slot is given up and made anew: 150 and 220 times in fresh2 and step3k a slot refused a job for that | the same with 11 slots would be some 0.1 s for each new compile. see "New programs" below. Until that is shown a new program costs a slot, as today |
| A job into iOS's picture | the CPU waits for the job before it (`foreign`) | the GPU waits, but only for jobs of the same row; for any other the CPU as today |
| Asking whether there is time | right before each kick | once before the first kick, with room for the whole row; before each later one only whether the turn is still ours, without waiting |
| Limits of 5 and 20 ms | from the end of the job before | the same, for each job. The user's; not changed |
| Memory of a slot | not counted | to be read in `row`'s run beside iOS's 11 connections |

**New programs without a new slot: what is known** (2026-12-25, by reading; nothing is shown).
- The driver's interface to the firmware (TI's `rgx_fwif_km.h`, the phone's build) has commands to clean and drop the GPU's second-level cache and its page tables' caches, and **none for the shaders' instruction cache.** Whether the firmware drops that at each kick it does not say. No capture of ours shows a program written where the GPU had read before and used after it.
- So `SMELT_UI_APPEND=1` (a program where zeros were mapped) rests on a guess: the GPU may have fetched the zeros behind the program before it.
- *A form that asks for less:* each program in pages of its own, mapped only when it first comes. An address that was never mapped cannot be in any cache, and a new mapping between two jobs is what every new texture of a session does already. Price: up to a page a program, of an area of 2 MiB.
- *What is asked of the phone,* iOS off, a package of its own with its bar written before: job A in a slot; then a program A does not have, in pages newly mapped, in the same slot; its picture must be Vulkan's; A again after it. And once the form with zeros, to know whether the pages matter. **Not frozen; the user is asked for it by itself.**

**When something fails:** nothing more is kicked; the CPU waits for what is under way, by the limits; then the word is "not drawn" for the whole row, and only then. A job that is late is a hang, as today: no more submits in this process. A dropped job shows in its fence's status and in the look at its landing buffer; into the screen's picture the look is as today, before the
first and after the last of the row, so a drop in the middle is seen only by its fence. That is less than single turns have, so a row goes in Vulkan's stead only if each of its passes was proved alone.

**Named refusals, each for the whole row:** `row-pass` (a pass that cannot be ours), `row-slots`, `row-levels` (a reader of several levels whose placing is not known), `row-order` (a pass draws where a job of another turn still reads), `row-restore` (more than one shared picture to put back).

**The smallest first step that a run can judge: the four passes of home's small chain** (68x72, 34x36, 17x18, 8x9) in one turn, dry. All clear, all land, only the first reads something from outside; each of the others reads the one level before it. So it needs none of the hard parts: no picture of iOS's is drawn into, nothing is put back, no reader of several levels, 4 slots of the 6 there are.
| | |
|---|---|
| New for us | jobs of one row wait for each other on the GPU; a job reads the landing buffer of the one before; one turn with four records |
| New for iDroid | a row is held open until something ends it; one signal and one wait; four landings (`encode_landing_before` takes them already) |
| The word | always "not drawn": Vulkan draws all four, and nothing of ours reaches iOS's image |
| Right | all four pictures equal to Vulkan's in at least 20 turns, each changed by our job; not one different. *One wrong picture ends rows in the process* |
| It shows besides, not judged | how long one turn for four holds Vulkan against four single ones, and the four 3Ds by the kernel's clock. Expected: 3 to 5 ms against 20 to 35 |
| Says nothing | under 20 turns, or a level of one colour |

**The seam with iDroid** (agreed with aac35f24977905329, 2026-12-25):
1. iDroid says where a row ends: an encoder of another kind, an event, the command buffer's end. In the first step a row is a run of passes into the levels of one texture.
2. When it has ended iDroid asks once, `set_rows(asked, given)`: `asked(&RowRecord)` on the guest's thread, quick, by names and records alone. No: the whole row is Vulkan's, and nothing was signalled.
3. Yes: one signal, behind the copies of what the row reads from outside; one wait, ahead of the first pass; one `SharedTurn`, which counts as one. `given(RowRecord, SharedTurn)` on the hook's thread.
4. `RowRecord.passes`, in order: `RowPass { seq, record, drawn }`. `drawn: Vec<RowSource { texture, levels }>` says for each texture, level by level, which pass of the row drew it last. iDroid copies nothing of those.
5. Smelt reads its own landing buffer for them, and its own fence keeps the order (hCheckFence, the one that ran in `row`).
6. All or nothing. A level that a draw reads and no pass drew, a job that fails or is late: "not drawn" for the whole row. In the first step the word is always that.
7. The level a draw names is right only after the commit, so Smelt checks it once the turn is its own, before the first kick.
8. The compare: all four levels are copied out behind the last pass, each into its own pass's `record.after`. (A copy between the passes would end the run.)
9. A row with two targets over the same bytes is refused by iDroid, which alone sees it.
10. Putting a loaded picture back *and* landing in one turn needs a fifth segment in rt. It is built when the screen's passes join a row, and no row draws into iOS's picture without it.

**Conditions of the coordinator for the phone:** no row before land5 (126x126) is right, and before a chain's single levels have landed by themselves with fresh copies.

**In this order,** each piece alone and off by default (`SMELT_UI_ROW`):
0. The first step above.
1. The plan of a row, without any GPU: from the passes' records to jobs, waits, groups, what is put back, or a refusal by name. Held on the Mac against run1's 512 rows and against the table above.
2. The session with up to 24 slots and GPU waits inside one row, on the Mac's fake kernel: a failure at each place of a row of 11; nothing kicked after it; no memory written before its reader is done.
3. iOS off, a full row whose passes really read each other, each picture against Vulkan's: `row` had each pass's own recorded sources and does not show this. (The first step shows it for four.)
4. In a turn, dry; then with the user's yes.

**Expected, before anything is measured:** a row of 11 holds Vulkan for 5 to 7 ms at the signal, 3 to 4.5 if it was made at the commit (CPU by section 10: 4.6 and 2.6, the GPU's 2.0 to 3.5 beside it, one more gap for the levels); eleven single turns are some 50 to 90. Two rows a picture do not fit into 8.3 ms with the first and just may with the second, so making at the commit is part of the goal, not an extra.
**Would end it:** the GPU not seeing programs in memory that held zeros, for then every compile costs 11 slots; or more than 12 MiB a slot that is not shared, beside iOS (a choice: some 130 MiB for 11).

### 15. The first pictures that landed (land5 [phone], 2026-12-25), and why land68 has none
**land5: right by its frozen bar.** 40 of 40 dry landings of 126x126 are EQUAL to Vulkan's picture; Vulkan was held 3.3 ms (median). land2 to land4 landed nothing: the job's length was not the buffer's (cured, diff b3), then a size whose passes neither load nor clear (they are drawn as clears now).
**land68 says nothing:** each of its 560 passes had its source copied ahead (a 42x46 picture, 16 KiB), and none was drawn. Our landing looked for the copies before it waited for its turn, when they had not run; behind the wait they were there, and were taken for mapped. The way into shared images waits first. Found by reading; the cure is a846dece5ad5ac379's.

### 16. A row with a pass of undefined contents (2026-12-25; off, not on the phone)
`SMELT_UI_ROW_DONTCARE=1` beside `SMELT_UI_ROW=1`. A pass that neither loads nor clears was refused (`row-undefined`), and its whole row with it. With the switch it goes by the rule of a single landing (land5): drawn as a clear to zero, and only once an equal copy of just these
draws had every pixel written. Without that copy the row is Vulkan's, and the next such pass is copied, three times at most; if its draws leave pixels out, the refusal has its name again. The proof is asked for once more when the row is drawn.

**What it admits today: nothing.** iDroid's rows are passes into the levels of one texture, and no such pass has undefined contents (`$PVRSP/landing/dontcare/count.py`, `phone.py`):
| | counted | rows | with undefined contents |
|---|---|---|---|
| Today's row [rec, run1, all 21,569 passes] | next to each other, each another level of one texture, not loaded | 1,792 (7,217 passes) | **0** |
| the same [phone, the compared passes of all logs] | passes into a further level: 731 | all clear | **0** |
| Any landings next to each other, one format [rec] | not built | 2,217 (8,400 passes) | 1 (2 passes) |
| The row from event to event, screen and loads too (section 10) [rec, as iDroid had cut them there: section 18] | not built | 1,598 of 1,730 that the planner takes whole | **298** (4,054 passes, 326 of them undefined) |
| the same [phone, 8 runs with the line `turn: rows:`] | the line names 8 or 16 of 512 orders, 48 to 65 % of the rows | 41,000 to 58,400 a run | 5,300 to 12,400 at least |

- iOS's 331 such passes in run1 have one level each; 283 stand right behind a pass of the screen and 317 right before one. So the rule is worth something only when a row holds the screen as well: then for about one row in five.
- Of 856 compared passes with undefined contents on the phone 814 had every pixel written (126x126: 513 of 523; 164x164: 143 of 164; 174x174: 85 of 96; 212x212, 208x208, 294x294: all 73). The others stay refused.

### 17. RGBA16F landings: what is decoded and what is not (2026-12-25, on paper; from the notes and tests, the captures were not read anew)
**Which passes** [rec, run1]: 3,563 into RGBA16F, 2,204 load and 1,359 clear, none is undefined. Every clear is zero (17 of 17 kinds). The planner takes 1,955 and 1,318 of them that fit into 780x1740; 240 more load 832x1792.
**On the phone:** 341 compared by copies, all EQUAL bit for bit (114 cleared in 41 sizes, 227 loaded in 7), in our full target. A landing: none yet; what came on the phone loaded, and iDroid offers no landing that loads.

**One that clears, full rows: nothing is missing.** The job is the one that was EQUAL by copies, word for word; the target's address and its memory's length (0xa60000) are all that differs, and both follow the rule BGRA8's landings showed. Tested on the Mac. *It needs a run:* `SMELT_UI_LANDING_SIZE` unset or set to a size that clears.

| Field | Seen with | Decoded? |
|---|---|---|
| Image state, width and height ((W-1) & 31, (W-1) >> 5, H-1) | 8 widths and more, 32 to 832 [cap] | yes |
| Image state +0xc and 3D +0x10c, pixels from row to row | 112, 304, 784 for widths 100, 300, 780, RGBA16F alone, cleared (capshare2, capshare1); rows as long as the width at 8 sizes | yes |
| Clear values as halves at tile words 0 and 1 | exact halves; how others are rounded was not measured | for exact ones; others `ui-clear-colour`. iOS asks for zero only |
| End-of-tile words 0400019c / 0000019c, 3D +0xf8 001a2100, state +0 000e029c | the same in every capture of the format in rows | constants of the format: they say nothing of other formats |
| Colour 0 at tile word 0 | word 0 only, in all captures and grabs | not a field for us: any other word is `ui-tile` |
| Background for a load: descriptor's mask 000f0002, 3 clear words, 04001100 | 4 sizes, constant (capui1 `h_*_ld`) | taken as they are, for RGBA16F + RGBA16F alone |
| The loading program, 15 words | the same in capui1, cap21 and iOS's grabs | **no.** Used whole; its first bits are not understood |
| Partial render of these formats: 3D +0x1f0, +0x220 bit 19, the common reload program | one form, never seen at work | **no.** Such a pass must fit without one (`Load::fits`); `SMELT_UI_SPILL` does not cover it |

**One that clears, own rows:** each field above is decoded, but no capture has them together: rows longer than the width were captured for RGBA16F alone, and RGBA16F with the second RGBA16F behind it only in rows as long as the width (5 sizes). The code makes that job already (test 98x98). So the first such landing shows something new and goes by itself, after own rows in BGRA8.
436 passes (293 clear, 143 load) have a side under 20, where `passes::rgba16f_target` refuses a target of that size; a landing in own rows goes past that rule (`force`), as in section 13, 2. With full rows the question does not arise.

**One that loads (62 % of them): the words are there, the contents are not.**
1. *iDroid:* `lands` refuses a pass that loads. Needed: what the level holds copied into the landing buffer ahead of the turn, in the buffer's rows, and `RecLanding::loaded` set. Our half takes that already (`land`, `Buffer::loaded`; tests with a load, both formats).
2. *Full rows:* no word is missing; the same job loaded right by copies 227 times.
3. *Own rows and a load:* **not captured in any format pair of RGBA16F.** SHARED-TARGETS had it as an open cell (two attachments, RGBA16F, LOAD, longer rows). By the rule: three row lengths with a load, for the pair RGBA16F + RGBA16F, before the code may make it. `target` does not tell a load from a clear today, so this refusal has to be written (`landing-row-load`) when loads come.
4. *In a row* (section 14) a pass that loads what an earlier one drew needs that picture in its own buffer: a copy between two jobs, or both in one buffer. Neither is written.

**832x1792** (240 passes, all load): 0xb60000 bytes in rows of 832, just what our map has room for; iDroid's landings end at 780x1740. A target of that size was captured with this very pair, loaded.
**In this order:** a size that clears, full rows; loads with full rows, once iDroid copies ahead; own rows with a clear; the capture with three row lengths; own rows with a load.

### 18. The row from event to event in one turn: the plan (2026-12-25; of the code only step 1)
Asked for by the coordinator; it takes the place of "In this order" in section 14. **One design** with aee277e35403c93ec's picture timing (`uilive/picture.rs`, `$PVRSP/hybrid/picture`): hers measures what such a row costs, this one draws it. iDroid's side is aac35f24977905329's answer, by reading its tree; "supposed" is his word.

**The form: everything lands, the screen too.** Every picture the row draws (one level of one texture) gets ONE buffer of ours for the whole row. A pass that loads such a picture draws on in its buffer. At the end Vulkan copies each buffer into its picture, if the word says drawn.
- Section 14 wanted the screen drawn straight into iOS's picture, and a fifth segment that puts it back when a later job fails. That is not needed: nothing of ours touches iOS's memory before the word, so *all or nothing* holds by itself. One copy of the screen it costs either way, at the end here, ahead there.
- A dry run is the same row with another word. What is tried dry is what would run for real, but for the copy at the end.

**The rows as they are** [rec, run1; counted by step 1 itself, `ui_census --whole`; `$PVRSP/landing/wholerow/steps.py` and aac each counted the same rows by another way]. Sections 10, 14 and 16 counted rows as iDroid had cut them in the recording (1,066 times by time, 82 by the deal to two threads). From event to event they are fewer and longer:
| | as iDroid cut them | from event to event |
|---|---|---|
| rows of two passes or more, their passes | 1,730, 15,986 | 1,125, 16,359 |
| Settings' (with the chain of 512x224): rows, passes at the median | 512, 11 | **411, 15** (90 %: 17) |

**What one turn must hold** (from event to event, all of run1; median, 90 %, most)
| | how often | what it takes |
|---|---|---|
| Pictures, one buffer each | 13 (17, 55), 6.4 MiB (9.8, 18.9) | the lengths of section 13 and the two full ones |
| Loads what the row drew before | 2,096 of 5,127 loads | the same buffer, after the job that drew there and after those that read it since. No copy |
| Loads what it did not draw | the other 3,031: 3 pictures a row (4, 8), 5.7 MiB (7.2, 11.9), nearly all of it the screen | copied into the buffer ahead, by iDroid, in the buffer's rows |
| The screen's own passes | 3 (6, 31) | nothing of their own: a picture like the others, and the largest |
| Reads one level the row drew | nearly every pass of a chain | the buffer as a plain picture: built (`row::land`, lodpic2 [phone]) |
| Reads several levels the row drew | 1,735 times | the levels put into the vendor's layout by the CPU (`uimips::place`), so a new GROUP begins: the CPU waits for what is under way. 2 groups a run at the median, 9 at most. Every such chain has a layout we know |
| Both formats, BGRA8 and RGBA16F | every row of Settings | a kicker for each format in one row: `SMELT_UI_ROW_ANY=3` (below); `row-format` without it |
| DontCare | 327 passes | built (section 16): a clear, once every pixel was seen written |

**Built already:** one turn with several jobs that wait for each other on the GPU (`uishared::row::land`, on the phone first with row4); a landing buffer as target and as source; loads out of a landing buffer (`uishared::land`, tested, never on the phone); rows of the pass's own width (landrows [phone]); copies ahead (land68b [phone]); DontCare; the compare.

**Missing in Smelt:** the plan of a row over any pictures (step 1); one buffer for several passes; both formats; groups; more than 6 address spaces (`PvrExecutor::ui_room` is general, says aee, and stands behind `timing`; slots cost 7 to 12 ms each to make, so all are laid once before anything holds Vulkan).

**Missing in iDroid** (nothing is changed yet):
1. *Rows over different pictures.* rt allows it; the hook does not: only textures with levels take the row's way, `Chain` has one target, one format, one size and one compare copy, 8 landings at most.
2. *Loads:* rt takes a loading pass into a run, `lands` refuses it. The copy ahead needs a form for one level in the landing buffer's rows; the routine below it has a row length already. `RecLanding::loaded` stands ready.
3. *The screen:* `Landing::plan` and `Ahead::takes` refuse shared images by name; letting them in should be enough (supposed).
4. *One landing for each picture,* in the order of the last passes, and the number of passes it stands for, so that rt can still refuse what does not fit.
5. *Who loaded whom:* a row says today which pass drew what another SAMPLES. It must say the same of what a pass loads.
6. *The cut by time* must wait for the whole run, not only inside a chain (`$PVRSP/landing/diff-keep`, green, not applied). 481 of 1,003 rows have one inside. Price: the GPU starts up to some 2 ms later for 15 passes (his estimate). The cut by the deal cannot wait; 20 rows.
7. *Two pictures over the same bytes of a heap:* 332 of 1,003 rows (95 of Settings' 411). Behind the row the first one's bytes are the second's, so a dry run cannot compare it. First such rows are refused by name (rt must tell; the hook sees only that a texture shares); then a copy for the compare between the passes, a new call in rt.

**The limits** (the user's, as the code has them beside iOS, `PvrExecutor::beside_vulkan`)
- *Late over 5 ms, a hang at 50 ms, 300 ms without a fence* are counted **for each job**, from the later of its kick's return and the end of the job it came after. A row of fifteen good jobs breaks none of them. That stays as it is.
- *iDroid takes a turn back 300 ms after Vulkan came,* and lets nothing begin after 200; after that it gives no turn any more in the process.
- **How long a row holds Vulkan is limited by neither, and nobody has said a number for it.** Nor does anybody stand for a figure: aee reckons 3 to 7 ms for a third of a picture, over 5 for the part with the large pass, and all of it with kept jobs, which cpu1 has just shown wrong; with jobs made anew far more. A row from event to event is nearly a whole picture.
  So: **no whole row goes to the phone before picture1 has run** (its figure `all` of the way Row, and each round's spans), and what a row may hold is the user's to say, with that figure before him.
- Until then a guard of our own: a row is asked for only if, by the times its shapes had in this run, it ends within the number the user gave; else it is Vulkan's by name (`row-long`; built, see below). Before each kick the turn must still be ours, as today.

**If our half fails in the middle** the word is "not drawn" for the whole row, whatever was finished:
| what fails | what we do | what Vulkan does |
|---|---|---|
| A pass is refused before the first kick | no kick | draws the row at once |
| A later job is refused, or the turn is no longer ours | no more kicks; the CPU waits for those under way, for they read what Vulkan gets back | then draws the row |
| A job is dropped (its fence came, its buffer is as it was) | **corrected below:** its fence says nothing. The first job of a cleared picture is seen by the look at its buffer; one that goes on in a picture is not, and dry the compare finds it. The row's pictures are thrown away | draws the row |
| No fence in time | our session ends for this process, its buffers go to nobody (`poison_keep`); the word is "broken" | iDroid takes the turn back at its limit and draws the row. What our late job still writes is our buffers alone |

In each case the passes find what they would have found, for we wrote nothing of iOS's. For a real row that holds up to the word. *Behind the word stands what nobody has shown:* Vulkan's copy OUT of a buffer we drew. Every run so far was dry, so those commands never went (aac). It needs a step of its own, beside section 11's list, and the user's yes.

**How a dry run shows it right, with nothing of ours on the screen.** The word is always "not drawn": Vulkan draws all passes, and the screen has its picture. Behind the row iDroid copies out every picture the row drew, and each is compared with our buffer, pixel for pixel.
- One compare for each PICTURE, as it is after the last pass that drew there. What an earlier pass drew is in it unless a later one covered it; such a fault would not show, nor would anybody see it on the screen. No picture of run1 is cleared twice in one row, so none is lost whole.
- It counts only where a picture has more than one colour and our jobs changed it. One pixel off ends the rows for the process. The first wrong picture in the row's order says where to look.

**The steps** (runs: passes that the planner of step 1 takes together, next to each other, two at least; each step with those before it; from event to event; a pass of undefined contents taken for proved)
| step | tested alone by | all of run1: runs, passes of 16,359, rows whole of 1,125 | Settings: turns for its 411 rows, rows whole | needs of iDroid |
|---|---|---|---|---|
| today: levels of one texture | row4 [phone] | 1,614, 7,022 (43 %), 0 (`steps.txt`) | some 820, 0 | has it |
| **1** the plan of a row, no GPU | the Mac, against run1 and aee's waits | admits nothing itself | | nothing |
| **2** any pictures that land, one buffer for each, with DontCare | the Mac's fake kernel; then dry | 2,016, 8,007 (49 %), 0 | 823, 0 | 1, 4, 7 (refusal) |
| **3** loads | the same | 2,016, 8,393 (51 %), 0 | 823, 0 | 2, 5 |
| **4** the screen | the same | 2,571, 10,326 (63 %), 8 | 922, 0 | 3 |
| **5** both formats | iOS off, then dry | 2,206, 14,156 (87 %), 49 | 822, 0 | nothing more |
| **6** readers of several levels: groups | iOS off, then dry | 1,171, 14,717 (90 %), **649** | **411, 411** | nothing more |

These are counts by what the passes are. To be taken off them: a third of the rows while 7 is a refusal, and half of them while 6 cuts them.

**Read from it:**
1. **No step pays alone.** Up to step 5 Settings has not one whole row and two turns in each. Both formats bring its passes from 63 to 94 % (`steps.txt`), and only the groups make one turn of a row. So 2 to 6 are built and tested one by one and judged together.
2. The DontCare passes are the screen's neighbours; without them 4 % fewer passes and a quarter fewer whole rows at the end (`steps.txt`).
3. What ends a run at step 6: 648 passes that render a part of their target, 709 of a kind without a turn (depth, ASTC, lines, points, empty), 310 that the planner refuses (most for their format: 542, 554, 550), 15 over 780x1740. None is in Settings' rows.
4. The part that decides is not in the table: whether Vulkan may be held that long.

**What ends the plan:** the time a row holds Vulkan is over what the user allows, even made at the commit; or row4 is wrong; or the kernel refuses some 20 address spaces beside iOS and going in waves (a slot is laid again once its job is done) costs more than it saves.

**Step 1, `platform/src/uirow.rs`.** In: the row's passes, each with its plan, its picture, and by level who in the row drew what it reads or loads. Out: the buffers; for each pass its buffer, whether it clears, goes on or finds what was copied ahead, what it reads from which buffer, whom it waits for, and its group; or the refusal by name. The rule for the waits is aee's, with her correction:
a pass waits for those that drew what it reads, for the last that drew its own picture, and for those that read *its buffer* since. Who read Vulkan's memory is not disturbed and not waited for. So the waits are a part of hers, and her GPU time bounds this form from above. **Over run1, at step 6: 12,317 waits, by her rule 37,680, and not one that her rule does not have** (`ui_census --whole` stops at the first).
Refusals: `row-short`, `row-pass`, `row-part`, `row-format`, `row-size`, `row-undefined`, `row-load`, `row-screen`, `row-level`, `row-levels`, and where what the row says of itself does not hold together `row-order`, `row-view`, `row-loop`, `row-again`, `row-alias`; in the row itself `row-dropped`. Of the driver, not of the plan: `row-slots`, `row-long`, `row-limit`, `row-memory`, `row-room`.

**Steps 2 and 3, Smelt's side** (2026-12-25; off, not on the phone; `SMELT_UI_ROW_ANY=1`: any pictures that land, with DontCare; `=2`: passes that load too; `uishared/row.rs`, `uilive/row.rs`)
- There is one way: `uirow::row` plans every row, the chains of step 0 too, and `uishared::row::land` draws what it says. With the switch off the chains' jobs, their order and their log lines are what they were.
- *One buffer for a picture.* Its first job has the buffer as a landing by itself has it. A later one goes on there (`Landing::on`), and the session refuses it unless it comes after the job that drew there before. A job that goes on is word for word the job of a landing that loads.
- *Copied ahead:* such a buffer is not filled and is touched only after the wait. At most some 66 by 66 of its words are read, before the first job and behind the row, so that a picture nobody changed proves nothing. Reading it whole would hold Vulkan 6.6 ms (land5).
- *Compared* once for each picture, behind its last pass; the line says by how many passes it was drawn. One that differs bars the shapes of all of them, for nobody knows which was wrong.
- *Refused besides what `uirow` names:* `row-landing` (passes of one picture with different buffers), `landing-load` (iDroid's word of a buffer and the plan do not agree), `landing-row-load` (RGBA16F loaded in rows of the pass's own width: never captured).

**The seam with iDroid** (agreed with aac35f24977905329; his diffs a to d, `$PVRSP/landing`, not applied): `RowPass::before`, the last pass before that drew the same picture; `RowSource` for every texture that is sampled; one `RecLanding` and one `after` for all passes of a picture; `loaded` where the first of them loads. `SMELT_SHARED_ROWS_TAKE=pictures,loads,screen,formats` ends a run at what is not named, so a loading pass costs the run and not the row; a picture cleared again begins a new run; 32 passes and 128 MiB of buffers at most. Cargo feature `pictures`.

**The failure table as tests** (`whatever_fails_in_a_row_leaves_it_to_vulkan`, and through all of `uilive` with iDroid's real turns `a_row_of_any_pictures_goes_the_whole_way`): Vulkan never comes; refused before the first kick; a later job refused; the turn no longer ours; no fence. Each time the turn ends once and never as drawn, behind the last job that went; the CPU touches our buffers alone; iOS's target, though it lies in shared memory there, is mapped for no job. Where no fence comes Vulkan goes on at iDroid's limit and nothing of ours follows. A picture nobody drew is found out by the compare and ends the rows.
**A job dropped in the middle of a picture** (my table above was wrong in it). The first job of a picture that clears draws into a buffer we filled, so a drop leaves the filling. A job that goes on finds the picture of the one before, and a drop leaves that: the buffer looks drawn. Dry, the compare with Vulkan's picture finds it. A real row has no such picture.

*What the kernel gives for a job, and whether a dropped one shows in it* (`$PVRSP/landing/drop/times.py`: the 84 jobs of iOS-off runs of which both the times and the changed pixels are written down; 42 changed none, 40 of them the drop series of 2026-12-23, whose scissors' table ran over; in one of these, `d-0-0`, every draw had been emptied, so it says nothing)
| | dropped, or nothing drawn | drew | tells them apart |
|---|---|---|---|
| Status of the TA's and the 3D's fence | 1, done without an error, in 40 of 40 | 1 | **no** |
| 3D's end after the TA's end, us: least, median, 90 %, most | 45, 247, 405, 567 | 48, 542, 2,096, 4,296 | **no:** 23 of the 42 that drew ended as soon as the slowest that did not. One drew 683,280 pixels in 72 us |
| TA's end after the call's return | 315, 453, 733, 961 | 55, 539, 757, 1,370 | no |

The status was never printed for them, but it follows: our code takes the kernel's time of a fence only if its status is 1 (`signalled_at`, so already in 358a49a, before the series), and all 40 have those times. This is one kind of drop. Of the other one seen (a read of what is not mapped, shadow105) only that its fence came is written down.
*What a drop does to the picture:* all or nothing, as far as seen: in 56 readings of dropped jobs of the series not one pixel had changed.

*An answer for a real row that rests on nothing unproven:* **the CPU looks between.** Where a pass goes on in a picture, the CPU waits for the job before it, reads some words inside the new pass's scissors, and reads them again behind its job, before the next one goes on there. If none is another, the row is Vulkan's. A pass that really changes nothing there costs the row and never a picture. Price: a gap of some 250 us (section 14, `plug`) and two small reads for each of 2,096 such passes in 1,171 runs, 1.8 a run.

*An answer without the gaps, if one thing holds on the phone (a proposal, not built):* each pass gets a buffer of its own. A pass that goes on LOADS from the last buffer and STORES into a new one that we filled; then every job is seen by its own buffer behind the row, and nobody waits in between. The two addresses are two words, both known: the target's state at 0xf040011000 names what is loaded, the end-of-tile program what is stored. No capture and no job of ours has them different.
**The smallest run that would show it:** iOS off, three submits of recorded jobs. (1) A pass of 780x1740 that loads, as today. (2) The same with the store into a second buffer: right if the second holds the picture of (1) in every pixel and the first is unchanged. (3) `each17`, the job that is always dropped, in the form of (2): right if its second buffer is still our filling.
*Corrected when it was built (2026-12-26):* three places name the target, not two. The state at 0xf040011000 has a copy at + 0x40. The background's first word (04001100) names the first, and that is what loads; the end-of-tile program's data (3D +0x1e8, the background's second word, 04001104) names the copy. So the first state alone goes to the loaded buffer, and the copy stays with the store's address (`uitwo::load_from`, eight words). If the GPU loads through the copy after all, our filling shows where the pass draws nothing, and the run says so.
And `each17` is dropped only as it was RECORDED, with its table of scissors 128 bytes too short; `ui_replay` cures that by now, so the run sends the recorded end. The session refuses such a table (`ui-scissors`), and goes on refusing it: a tool alone can name one wrong end, once, before its first job (`Session::let_one_be_dropped`).
**The package is prepared, not run** (`$PVRSP/twobuf`, `examples/ui_two.rs`; it needs the user's word, being submits of our own driver): the three, and in a second process a job that waits for two others.
Not looked at: what the firmware writes into the kick's sync primitives, and its performance counters. Nothing in our records says they would differ.

**Step 5 and the guard, Smelt's side** (2026-12-26; off, not on the phone)
- `SMELT_UI_ROW_ANY=3`: as `=2`, with BGRA8 and RGBA16F in one row. Each pass gets a kicker of its own format, each buffer is filled, read and compared by its own pixels. A pass's job is word for word the one of a landing by itself, whatever stands before it in the row. Not lifted: an RGBA16F pass that loads in rows shorter than the full ones (`landing-row-load`, section 17). iDroid's word for it is `formats`.
- `SMELT_UI_ROW_MOST_US=<us>`: the longest a row of any pictures (`SMELT_UI_ROW_ANY`) may hold Vulkan. **Without it none is asked for, and there is no default:** the number is the user's, after picture1. The rows of one texture's levels (step 0, row4) are not touched by it.
- What a row is expected to need: **of a kind that went before, the longest that one of its last four held Vulkan,** whether that is more or less than reckoned (since 2026-12-27; a kind = the passes' shapes, pipelines, sizes and formats). Of the first of its kind: the making of all its jobs, measured as they were made once for their slots; for each pass the slowest of its shape's last eight jobs by copies, without their making, and, of one that had to make its slot, without the slot and the first writing of its memory (in landrows 61 of 79 did, and the row was forecast at 200 ms); and the most that one of the last four rows of any kind took beyond such a sum. Over the number: `row-long`. A shape without a time in this run: not now (`a time of its shape`), as with a missing proof.
- Why not the sum of single jobs alone, as it was at first: aac reckoned it from the phone's logs, 70 to 124 ms for a row of Settings, 114 where a pass is copied once and that one is cold (`$PVRSP/landing/whole1/forecast.py`), against 10 to 16 ms that aee expects; and it could only grow.
- A row whose kind was once over the number is not asked for again in that process. That is meant so: the number was not kept.
- What it does not know: what a first row takes beyond its passes, the placing of the levels of a reader of several above all; and a GPU at a lower clock than before. **It is a forecast, not a limit:** a row that began may hold Vulkan longer than the number, the first of its kind most likely, and iDroid's 200 and 300 ms stand behind it as before.
- `row-limit` (2026-12-27): the limits of triangles (`SMELT_UI_TRIANGLES`), scissors and corners that every job of ours has are asked when iDroid asks for the row, not only as the job is made, when Vulkan waits already.

**The slots of a whole row, made before Vulkan is held** (2026-12-26; behind `SMELT_UI_ROW_ANY` alone, not on the phone; `uisession::make_room`, `uilive/row.rs`)
- A slot takes a job by its target's length and by the programs in it, so room is made for a row that came by, not as a number. And iDroid makes the landing buffers only for a row it was told we take (seen with its own other half, `rowkit`): how they lie is not known when it asks. So the first row of its kind, which lacks nothing else, takes its turn, reads that, and **lets Vulkan go on at once with nothing sent**. Then our thread makes the row's jobs once, sends none, and gives each that finds no slot one of its own. The next row of that kind goes.
- One slot at a time, each after a look at Android's free memory: at least 1200 MB before the first, 700 before each (`picture`'s figures). Under 700 after anything our thread did, all of them go back. No turn is given while slots are made. At most 32 of them, beside the `SMELT_UI_SLOTS` of the other jobs, which neither take them nor lose theirs; at most 40 times in a process, 2 s apart.
- **While a whole row goes, the session makes none** (`make_none`): a job that finds no slot is refused, and the row is Vulkan's. So the forecast has no slot to add, whatever happened in between.
- Its price: one short turn for each new kind of row, and the memory. How much 15 or more slots take beside iOS is not measured; the 700 MB are a margin, not a figure.

**Step 4, the screen, Smelt's side** (2026-12-26; off, not on the phone; `SMELT_UI_ROW_ANY=4`: as `=3`, and a picture in shared memory lands like the others. iDroid's half is aac's (d), its word `screen`, BGRA8 alone)
- Our job draws into the landing buffer; the shared memory is never mapped as a target. A pass that reads the screen before the row draws it reads it where it lies, as in a turn of one pass; one that reads it after reads our buffer.
- **`row-alias`, new:** Vulkan has drawn nothing of the row while we do, so shared memory is as it was before the row. A pass that reads or draws, by ANOTHER texture, the memory of a picture the row drew, and of which iDroid does not say so, would get the old picture. It is known by the memory's number, and the row is Vulkan's.
- **What the Mac cannot show** (no shared image can be made there, aac says the same of his half): that Vulkan copies the screen into a landing buffer ahead and out of its own image behind the row, in the layouts and with the hand-overs a shared image has; that a job of ours reads the screen where it lies while a row, and not one pass, is held; what 5.4 MB more each way cost; and whether anything of iOS's shows the screen's memory while the row is held. Our tests put a shared picture into the row's records and see that nothing touches its memory; iDroid's part in them is made up.
- Its other price: with `screen` a pass into the screen has no turn of its own any more, so the dry runs into iOS's own image stand still in such a run.

**Step 6, groups, Smelt's side** (2026-12-26; off, not on the phone; `SMELT_UI_ROW_ANY=5`: as `=4`, with passes that may read several levels the row drew; nothing more is needed of iDroid)
- Before such a pass the CPU waits for all jobs that went, asks whether the turn is still ours, reads the levels out of their buffers, and the job takes them in the vendor's layout, as every pass with levels drawn by copies does (`uimips::place`). A level the row did not draw comes out of the texture's copy; if none is there once the row has its turn, `row-levels`, before Vulkan is waited for. (Not when iDroid asks for the row: it records its copies only then.)
- A pass that goes on in a picture of an earlier group is named after that job all the same: the session lets nobody draw on in a landing without it, and a job that is done holds up nothing.
- **What fails between two groups:** the turn is lost while the CPU waits, or while it places the levels; a job of the second group is refused; a fence does not come. Each time no further job goes, the word is "not drawn" (or "broken" without a fence), and no picture is compared. **And one thing is seen here that nowhere else in a row is:** a level whose job was dropped still holds our filling, so the row ends as `row-dropped` before anybody reads it. Not where the picture was loaded.
- *What it costs is not measured:* the CPU's wait at each group (some 250 us, `plug`), the reading of the buffers, whole as they are (a level in rows of the full target's length is 5.3 MB, some 6 ms; in rows of its own a few KB to 1.6 MB, which `SMELT_LANDING_ROWS=own` gives), and the levels through the job's memory. All of it while Vulkan waits; in the forecast it shows only in what the last rows took beyond their passes, so **the first row with groups may take longer than the forecast says**.

**The two halves held against each other** (2026-12-26; ours at `=3` to `=5` with aac's diffs (b) to (d), by reading `landing/wd`, by run1 and by the kit, `both_halves_of_a_row_of_every_kind`)
| ours needs | iDroid gives | |
|---|---|---|
| BGRA8 and RGBA16F in one row (`=3`) | word `formats` | fits, for RGBA16F that clears |
| **RGBA16F that LOADS** | (d): never in a row, `Takes::admits` has `!kind.half`. **(e), made for this:** word `loads-half` | was missing, below; with (e) it fits, shown by the kit |
| levels the row did not draw, for a reader of several (`=5`) | one copy ahead of the texture, all levels one behind the other, if NO pass of the row draws one of them; there with the turn, not when it asks | fits |
| a level that only a LATER pass of the row draws, read by an earlier pass | no copy (it counts as drawn); ours refuses it as `row-levels` | does not happen in run1: of 1,878 readers of several levels (813 in Settings) every one had all levels drawn before it |
| the screen (`=4`) | word `screen`, BGRA8 alone | fits by reading; no shared picture on a Mac |
| a row of up to 32 passes | 32 | fits: 31 rows of run1 are longer, none of Settings' |

**What was missing, and what it costs** (`$PVRSP/landing/wholerow/seam.py`, rows as they go from event to event):
| | turns for Settings' 411 rows | its passes | rows whole | all of run1: rows whole of 1,125 |
|---|---|---|---|---|
| step 6 with RGBA16F loads | 411 | 6,342 of 6,342 | **411** | 854 |
| step 6 without, as (d) is | 905 | 4,424 (70 %) | **4** | 152 |
(This count takes the planner's word from the census and has some more passes than `ui_census --whole`; the difference between the lines is what counts.) So the whole row stands or falls with it.
**What ours takes today,** seen by a test of ours (`a_row_goes_on_in_rgba16f_in_full_rows`): such a pass in a buffer with the FULL target's rows (6,240 bytes, 1,740 rows, 0xa60000 bytes), going on in the row's picture or finding what was copied ahead. In rows of the pass's own it stays refused (`landing-row-load`: never captured). So the diff that was wanted, and is made as (e) (`$PVRSP/landing/diff-row-e`, not applied):
1. `Takes::admits` lets a pass in that loads a half, with `loads` and `formats` (or a word of its own).
2. A picture of RGBA16F that ANY pass of the row loads gets a landing in full rows, whatever `SMELT_LANDING_ROWS` says; its `RecLanding` says so (`bytes_per_row`, `rows`, `memory.size`). All other pictures keep rows of their own. Which pictures those are is known when the row is given, before its landings are made.
3. The copy ahead into it goes in those rows, as into every landing.
Its price: 10.4 MB for each such picture; at the median 3 in a row of Settings (31 MB), at most 7 in run1 (73 MB), out of the 128 MB that iDroid allows itself for all landings, those of a row still being compared among them. A capture of an RGBA16F load in longer rows than the pass (three lengths, section 17) would do away with it.

**Not shown on the phone:** a job of ours that waits for TWO others. The fences are merged by the kernel first; the vendor does so with each of its jobs (GFX-NOTES), our logs have not one. It is the usual case here (who draws on waits for who drew and who read). picture1 has such jobs.

### 19. Whole rows of any pictures, iDroid's side: ready, not applied, not on the phone (2026-12-27)
- Six diffs, (a) to (f), `$PVRSP/landing/diff-row-*`, each with its tests and counter-tests; as one package `$PVRSP/landing/apply-row-f`, with the way back, both gone on a copy of iDroid (19,732 files the same as they must be). Off by default.
- What each is for: (a) a cut by time waits while a row may go on; (b) any pictures, one landing buffer for each; (c) BGRA8 pictures that are loaded, copied ahead; (d) the screen; (e) RGBA16F pictures that are loaded; (f) below.
- **(f) cures a fault of (d), found by reading:** a pass into a shared picture was offered a turn of its own at its end even as part of a row. Smelt takes one for every proved pass (`SMELT_UI_TURN=beside`), it is recorded behind the pass, and the row ends there. With the screen in the row not one whole row of Settings would have come. The Mac has no shared picture, so no test of rows could show it.
- **What the forecast said before it was changed:** Smelt asks for a row only if its forecast is under the user's number. Reckoned from single cold copies a Settings row of 15 passes came to 70 to 125 ms, and to some 200 in runs with landings, where most copies had to make their slot. Now the row's own making is measured, a slot's making is left out, and a kind that went before is taken at what it held. The first row of its kind then comes to 43 to 75 ms by those runs, 51 to 113 by six others (`$PVRSP/landing/whole1/forecast.py`, `stagefc.py`; estimates).
- **The first run is prepared, dry:** `$PVRSP/landing/whole1`, three stages (`SMELT_UI_ROW_ANY` 2, 3, 5), each on the user's word and with the user's own number. In Settings stage 1 gives the same rows as 2, and 4 those of 5: 823 runs of 3 to 6 passes at 2, 823 of 4 to 8 at 3, 411 whole rows of 15 at 5.
- Not known: how much memory a slot takes beside iOS; how long a whole row holds Vulkan (a guess: 15 to 45 ms); how long the proofs of all its shapes take.

**(g) and (h), for rows whose jobs are made ahead** (2026-12-29; `$PVRSP/landing/diff-row-g`, `-h`, packages `apply-row-g`, `-h`; not applied, not on the phone; section 20 says what for)
- **(g)** `Late::place()`: where a copy lies or will lie, once it is recorded. It says nothing of the contents, has no address for the CPU, and never waits. `LateBytes::is_at` says, once the bytes are there, whether they lie where the job was made for.
- **What a dry row never had: the word "bytes final" at its commit.** Behind each dry row Vulkan's pictures are copied for the comparison, in the same command buffer, and that copy counted as a write into a buffer of the app's. Copies ahead of a turn never counted.
- **(h)** leaves out exactly the buffers the hook makes for its copies: block and buffer are made in one call of the runtime, the block's only handle is let go there, and without one a block's number places nothing. Everything else counts as before. `SMELT_SHARED_OWN_COPIES=1`, off by default. The Mac exports no memory, so the exported kind is compiled for Android and not run.
- **What stands behind (h) if it is wrong** (a7648, branch row-ahead): each pass is held byte for byte the first 20 times it is made ahead in a row of its kind, what was read at the commit against what is there when the row goes; and every dry row's pictures are compared with Vulkan's. After those 20 it does not see a picture that a later pass of the row draws over, nor rows of one colour.
- **Shown from outside** by a7648 with iDroid's real word: four rows in one process, with the switch on made ahead but for the first (nothing was watched yet) and the one with a fill of the app's behind it; with the switch off none.
- **cpu2 is not held up by it** (by the code of 2104e64 and three logs): without landings there are no such copies, and no turn is given while copies are awaited. What counts there is a source copied behind a pass that had no kept copy: 95 to 211 in a run. How often iOS's own work denies the word nobody has measured: no run had it yet.

### 20. A row's jobs made before Vulkan is held (2026-12-27 to 29; steps 1 to 3 and kept jobs in rows written, off, dry, not on the phone)
**[P]** measured on the phone, **[C]** counted in the recording run1 (411 rows of Settings, 6,342 passes), **[R]** reckoned, **[S]** supposed. Scripts, the expectation and their output: `$PVRSP/hybrid/sources/rowahead` (`known.py`, `times.py`, `sim.py`, `EXPECT.txt`).

**The order of things, by the code** (iDroid with diffs (a) to (f)): the row's last pass ends; iDroid chooses the landing buffers and asks Smelt; it opens the turn, chooses where each copied source and each loaded picture is to lie, and records the copies, the signal and the wait; **the row is given to our thread**; the rest of the command buffer is recorded; **the commit, with the word whether the buffers' bytes are final**; Vulkan comes; we send; Vulkan goes on.

| of a pass | known when | made or laid before Vulkan comes? |
|---|---|---|
| its calls, pipelines, sizes, samplers | at its end | yes |
| its landing buffer, and those it reads: memory, rows, size | with the row | yes |
| its slot | before the row (f5559a5) | yes |
| what its buffers hold | at the commit, if the word says final and no shared picture lies over them | yes, from then on |
| a picture in shared memory that it samples | its place at its end; the job does not name its texels | yes |
| a copied source of one level | **its place when the turn is recorded**, but iDroid tells Smelt only once the copy ran | only with a word more from iDroid (step 2) |
| what a loaded picture was before | its place with the row, the texels in the turn; the job does not name them | yes |
| levels that the row drew and one pass reads together | their place could be known; their texels only when the group before is done | the job yes, if the texels are written later (step 3) |
| whether the row goes at all, the kicks, the waits | in the turn | never |

**How the 15 passes of the usual row fall [C]:** 11 (90 %: 12) need nothing but the commit. 4 sample a copied source of one level, two of them the large passes and one of those the very first; 2 read several levels (one of 512x224 with six, 0.6 MB, one of 104x32 with three, 17 KB). Some passes need both. The recording does not say which of iOS's textures are shared on the phone: here all but surfaces count as copied, so 11 is the lower end.

**What a job costs [P],** medians of land5, landrows and land68b, us: reading the buffers 233 to 371, making and checking 391 (1 draw), 768 (2 to 5), 814 (6 to 15), 1,484 (16 to 40), 4,338 (more), finding its slot 46 to 67, writing it 172 to 372, bringing in its pictures 3 to 65. **A usual row: 19.6 ms (90 %: 22.7) [R].** Of it the 11 passes 10.6, those with a copied source and no levels 6.4, the readers of levels 2.7.

**How long before Vulkan our thread has the turn [P]:** 4.9 ms at the median of 120 landings (10 %: 1.7, 90 %: 9.9). For turns into iOS's own image 2.2 (515 turns). Where in that time the commit lies was never logged: step 1 logs it (`committed`).

**What a row holds Vulkan [R],** ms at 396 MHz, median (90 % of the rows), by that time. The GPU's own time for 15 passes is 4.5 of it [R, from `row`'s 355 us a pass and G10], and that work Vulkan would be spared if our picture were used:
| | 1.7 ms before | 4.9 | 9.9 | needs |
|---|---|---|---|---|
| as built | 24.9 (28.1) | 24.9 | 24.9 | |
| **1. what is known is laid ahead** | 23.2 (26.4) | **20.9 (23.1)** | 18.0 (20.2) | in a dry row iDroid's diff (h), below |
| 2. and passes with a copied source | 23.2 (26.4) | 20.0 (23.2) | 15.9 (18.2) | iDroid's diff (g): `Late` says where its copy will lie |
| 3. and the readers of levels | 23.2 (26.4) | 20.0 (23.2) | 15.9 (18.2) | nothing |
| kept jobs alone | 17.4 (18.9) | 17.4 | 17.4 | `cpu1b` not wrong |
| 1 to 3 with kept jobs | 15.7 (17.2) | 12.5 (14.0) | 9.4 (11.6) | the same |
| and buffers in place | 12.9 (13.8) | 9.7 (10.6) | 8.5 (9.5) | `cpu2` not wrong |
| **4. and the levels placed by the GPU** | 9.9 (10.8) | **6.7 (7.6)** | 6.2 (6.9) | a program of ours |
Supposed in it: a kept job costs a quarter (the Mac's figure), large passes are never kept, placing levels takes 3 ms a MB, the first kick with its asking 1.1 ms (that one is [P], `row`).

**How to read the 6.7:** it is reckoned, nothing of it was measured on a whole row; it holds only with every step together (1 to 4, kept jobs and buffers in place), and with 4.9 ms before Vulkan. And **the hold is not the pace.** The hold says how long Vulkan stands still for one row, so how late a picture is. The pace is set by what the GPU has to do for a picture and by what our thread has to do for it, each of which must stay under 8.3 ms; making something ahead takes nothing off either.

**Read from it**
1. **Making ahead is not enough by itself.** There are some 5 ms before Vulkan comes and some 20 ms to make. Steps 1 to 3 take off what fits into those 5 and no more; what a row holds comes under 8.3 only when the making itself is cheap, that is with kept jobs and buffers in place, and when the CPU no longer places levels in the middle.
2. **So the order matters less than that all of it comes.** Kept jobs bring the most of any one step (7.5 ms), and then every pass must be able to go ahead (steps 2 and 3), or the time before Vulkan stays unused.
3. **"Well under 8.3" is not reached at 396 MHz on these figures:** 6.7 of which 4.5 are the GPU's drawing. What the CPU adds then is some 2 ms. For the pace not the hold counts but the GPU's whole picture and our thread's whole work, each under 8.3; the hold counts for how late a picture is.
4. **What is left after that is the large pass** (5 ms, not kept): a second thread for it, or a start at each pass's own end rather than the row's. Both only if the phone says so.

**In a dry row iDroid never says "final" today** (seen with its real half on the Mac, 2026-12-27: two rows, not final both times). Behind the row it copies Vulkan's pictures for our comparison, in the same command buffer, and those copies count as writes of buffers, though they go into memory of its own. So with step 1 on, a dry row is made in the turn as before, and says `row-ahead-not-final`. aac's diff (h) leaves out copies into iDroid's own memory; it is a package of its own, off by default. **Until it is there step 1 does nothing in a dry run, and our tests of rows laid ahead say the word themselves** (it is in the test's name and in its lines). One test does not: `a_dry_row_is_laid_ahead_on_idroid_s_own_word`, against `landing/wh` (feature `own_copies`): with `SMELT_SHARED_OWN_COPIES=1` a dry row is laid ahead on iDroid's real word, with a fill of the app's in its command buffer it is not, and without the switch none is. The first row of a process is never judged: before the first texture is watched rt keeps no writes, and says so by "not final".

**What says that the bytes were right.** Two things, for neither is enough alone:
- *Byte for byte, each pass the first 20 times it was made ahead in a row of its kind* (by pass, not by row: Vulkan may come while only the first are made)*:* once Vulkan is there, and before the first job goes, what was read at the commit is held against what the buffers hold then. One byte is another: nothing of the row goes (`row-ahead-bytes-changed`, with the pass, the buffer and the first byte), and no row is laid ahead any more in that process. The time it takes stands in the row's line by itself and is neither in what the row held nor in the forecast. After those 20 it costs nothing, and says nothing.
- *Against Vulkan's own picture, every row:* Vulkan read the bytes when it drew. That does not see a picture that a later pass of the row draws over whole, a row of one colour, or bytes that do not show; and it does not say why a picture differs.

**The plan.** Each step has a switch of its own, off by default, and is tested alone.
1. **`SMELT_UI_ROW_AHEAD=1`: what is known at the commit is made and laid before Vulkan comes** (written). `=2`: some rows with and some without, inside one run. Numbers are set aside for the row's jobs, so they may be laid out of order and still go in order; each job gets the slot it was tried with. When Vulkan comes meanwhile, making stops, the first job that can go goes, and the rest is made in the turn as before. Without the word, or with "not final", everything is as before. **Test:** the same jobs word for word, in the same order, behind the same ones; whatever ends the row leaves nothing laid; the rows with iDroid's real half once more, with the word said by the test. What is wrong with a later pass is now known before the first is sent. **Brings** the time before Vulkan, some 4 ms at the median [R].
2. **The place of a copied source.** iDroid: one method, `Late` `Late::place`, says where the copy will lie once it is recorded (the state `Recorded` has it already, nothing new is computed), without the address, and `LateBytes::is_at` whether it lies there in the end: aac's diff (g), written, not applied. Smelt: feature `place`, written; without it such a pass is made in the turn. Before anything goes the copy must be there and lie where it was said to (`ui-copy`, `row-copy-elsewhere`). **Brings** 1 ms by itself, 2.7 with kept jobs [R]. **Test:** the job made from the place is the one made after the copy ran.
3. **Readers of levels laid ahead** (written, with step 1's switch). Their texels are memory of the slot's own beside the job, not words inside it; the job is laid with the place, and the CPU writes the placed levels there between the groups, right before the kick (`uisession::Session::rewrite`; it refuses a job that has gone). So with the switch on, such a job is another than without it: the same picture, the levels at another address. The slots are tried with the same form. **Brings** nothing at the median while the time before Vulkan is full without it, up to the two readers' 2.7 ms where there is more; the placing itself stays.
4. **The levels placed by the GPU** (a83ae635496fe01cf's, branch `level-pass`, `uilevels.rs`; not in a row yet, not on the phone): a pass of ours that samples the levels in rows and draws them in the vendor's order into memory in rows. Then nobody waits in the middle and the row is one group. Nothing of the vendor's layout is guessed: it is `uimips::place`'s, which is measured. **Brings** some 3 ms: two waits and 0.6 MB read, placed and written by the CPU. Needs a program of ours; its picture can be held against `uimips::place` byte for byte with iOS off.
5. **Kept jobs in rows** (written; `SMELT_UI_KEEP=1`, off by default; on the phone only once `cpu1b` was not wrong). A kept job costs more than a patch: the first 20 of a shape, and every power of two after, are proved against the job made anew, and a new shape is copied. In a row Vulkan would wait for both. So while a row is made or waited for, a kept job is taken only if that patch needs no proof; every other pass is made anew, and **behind the row**, when Vulkan has gone on, made once more, where it is kept or proved. A shape that comes once a row therefore serves from its 23rd row on, one that comes twice from the 12th, and a run makes at most 40 rows: **to see much of kept jobs in rows a run needs more rows.** The proofs stay as they are (the coordinator, 2026-12-29); `SMELT_UI_ROW_RUNS` says how many rows a run may make: 40 without it, never more than 120, still 250 ms apart. Every pass of a row counts for the run's submits (`SMELT_UI_MAX`): 80 rows of 15 passes are 1,200 of them. With the slot by its number a job comes back to the slot that had it last. **Buffers in place** are still off in rows (`rings: false`), until `cpu2` was not wrong.

**What would end the plan:** the commit so late that under 1 ms is left before Vulkan (then 1 to 3 bring nothing; the making would have to begin at each pass's end); the word "final" seldom given in Settings; kept jobs over half the price of new ones on the phone (then a row's thread stays over 8.3 ms, whatever is made when); a row of ours longer on the GPU than 8.3 ms (`picture1`).
**What a run must say, and does:** `committed`, `laid`, `comes` in the row's line, `row-laid-ahead` (how many), and by name why none was (`row-ahead-none`, `-no-word`, `-not-final`, `-off`); `bytes-proved`, beside what Vulkan waited; for levels `levels-read`, `levels-placed`, `rewrite`; with kept jobs `row-not-kept` and `kept-for-later`.

**How it was tested** (Mac, 2026-12-29, with main c55a80e merged): the whole suite against `landing/wh` with every feature, and against iDroid's real tree; the 274 recorded jobs are the same with the switches off; the check for the phone with `place`. 22 faulty variants (`rowahead/mut.py`), each red; one was not at first: a row that never wrote its levels went unseen, until a test held what was written against `uimips::place` and against the address in the job's own entry. No GPU drew any of it: that the pictures are right only a phone run can say.

**Expected and come out:** expected 11 to 13 passes that need nothing but the commit: 11. 10 to 20 ms a row: 19.6. The time before Vulkan 1.5 to 2.5 ms: **wrong, 4.9 for landings.** 5 ms less by step 1: 4.0, for the first, large pass is not among those that are known, and the GPU stands idle until it is made. The levels 0.3 to 1 MB: 0.6. The sum after all steps 5 to 6 ms: 6.7.

## Not proven
- On the phone only shared images (shimg1) and turns without a job of ours (turn1) ran: not sampling an AHardwareBuffer's memory through a mapping of ours (0x303 is shown for an exported `opaque_fd` buffer, shadow131), nor sampling at 0x80_4000_0000, nor a target with rows longer than its width as built here
  (the screen's target is made as wide as its row instead).
- The turn: what a hold costs without our look, and with a job of ours; that Vulkan goes on after the limit (run 3). rt's own test of the hold (`every_device_holds_all_later_commits_at_another_drivers_turn`) needs a Vulkan device
  and was compiled, not run.
- The fifth change on PowerVR; what a segment of its own costs for every pass into a shared target. rt's test of it (`every_device_draws_a_pass_unless_another_driver_drew_it`) was compiled, not run.
- Scaled filtering is right in the vendor's pictures; our own job never did it on such a source.

## First runs, in this order
1. **Shared images alone**: done, shimg1. (Before it the black frame: shadow131, shadow132.)
2. **Turns without a job of ours**: done, turn1. `SMELT_HYBRID=shadow SMELT_SHARED_IMAGES=1 SMELT_SHARED_TURN=1 SMELT_UI_TURN=end SMELT_UI_TURN_MAX=20 SMELT_UI_TURN_FROM=300` (library with feature `turn`; the first 300 passes that could have a
   turn go by, for the boot's are blank). Nothing is submitted by us and nothing of iOS's is written. The log must show `turn: on, after passes, at most 300ms each`, `probe: End`, up to 20 times `pass N: After, Vulkan came after ...,
   in time: true; ... the CPU sees X of Y words not zero`, X above 0 in some of them, and `over: Smelt(Untouched)`; no `STOP`, and in every turn run no `hook off`: after that no turn is given. iOS must look right and stay smooth.
3. **The limit**: done, turn3. as 2 with `SMELT_UI_TURN=never SMELT_UI_TURN_MAX=3` (3, for a turn may end `Failed` before it begins; the first that Smelt takes is the last). One pause of 0.3 s; `pass N: taken after ..., and kept for good`,
   `over: Limit(true)`, then `turn: STOP: no more turns`, which is right here; others still open say `not taken: ...` or end `Failed("no more turns")`. The picture right, iOS goes on.
4. **Beside, in a turn:** `SMELT_HYBRID=shadow SMELT_SHARED_IMAGES=1 SMELT_SHARED_TURN=1 SMELT_UI=1 SMELT_UI_LOAD=1 SMELT_SHARED_SOURCES=1 SMELT_UI_TURN=beside SMELT_UI_MAX=40 SMELT_UI_EACH=4` (turn4 ran without the sources and had no turn; ui9 had 14 shapes, and each takes a submit by copies first). Each shape is compared by copies until it is equal, from then on in turns alone.
   `submit N: turn: pass ... beside, K textures in place`, then `submit N: turn: EQUAL`. Our target, their sources, in place or copied; nothing of iOS's is written. The
   summary's `shared-copy`, `shared-target-size` and `turn-load` say how many did not. **Without a line `submit N: turn:` the run says nothing**, neither good nor bad.
5. **Turns before the passes, without a job:** as 2 with `SMELT_SHARED_TURN=instead`. `pass N: Instead, ...`, the sums say `0 passes left out`. Vulkan draws every pass behind its turn, so a wrong picture here is iDroid's half alone.
   X may be 0: the CPU looks before the pass. Compare the frame rate with run 2: every pass into a shared target gets a segment of its own.
   Then the same with `SMELT_UI_TURN=marks`: the CPU writes marks into iOS's image and looks for them; `marks: Some(0) from an earlier turn, N put: true ..., there at once: Some(N) ..., after 3 ms: Some(N)`. Vulkan's pass, or the restore ahead of
   it, covers them. Dots on the screen: the restore does not work.
6. **The limit, before a pass:** as 5 with `SMELT_UI_TURN=never SMELT_UI_TURN_MAX=3`. As run 3; the pass must be on the screen.
7. **Beside, in the session, with kept copies:** as 4 with `SMELT_UI_SESSION=1 SMELT_UI_TAILS=1 SMELT_UI_SLIM=1`. The line `turn: steps us:` ends with `fence=1`, `brought`, `pictures`, `texel-bytes` and `texel-bytes-kept`.
8. **Dry, in Vulkan's stead:** as 7 with `SMELT_SHARED_TURN=instead SMELT_UI_TURN=dry SMELT_UI_SLOTS=6 SMELT_UI_EACH=12 SMELT_UI_MAX=120`, **the first GPU write of ours into iOS's image: with the user's yes.** Our job goes into our memory and into iOS's
   image, the CPU compares them, and Vulkan draws the pass whatever comes out. A shape needs an equal job by copies and an equal turn that changed something before it, all in one process (so `EACH`); a job into iOS's image needs a slot without a target of its
   own (so `SLOTS`). `turn: DRY: ... EQUAL ...; the job changed N pixels`, `over: Smelt(Untouched)`, `0 passes left out`. `NOT DRAWN: shared-unchanged` is harmless.
9. **In Vulkan's stead:** as 8 with `SMELT_UI_TURN=into`, with **a yes of its own**. Each shape goes dry first in this process, too. At most `SMELT_UI_INTO` (5) passes are really left out; after them they go dry again. Then `DRAWN into iOS's image, Instead`, for each `pass P over: Smelt(Drawn)`, and as many `passes left out of Vulkan's work`.

Over Vulkan's picture (`SMELT_SHARED_TURN=1 SMELT_UI_TURN=into`) needs no run of its own: it proves less than 8, and a job that breaks off leaves a mixture there that nothing repairs.

## The blur chain by copies (`SMELT_UI_CHAIN=1`), written before the code ran (2026-12-24)

- **What:** a pass into level n of a texture that reads level n - 1 of the same one gets that level as a plain picture without levels, cut out of the runtime's copy. No turn, nothing written into iOS's image, off by default. `platform/src/uichain.rs`.
- **Whom:** only draws by `variable_blur_downsample_frag_lph`. It reads its texture (slot 3) at one level, the first float of buffer 1, and asks for no size and no number of levels; in all 5,708 recorded draws that level is the target's less one, and 5,366 of them read the texture they draw into. The word is checked for every draw, in the data as it is after the commit (before it, 2,596 of the 5,708 were still wrong).
- **Refused by name:** `ui-chain-function:NAME` (any other function reading the pass's own texture: `variable_blur_frag_lph` blends levels and asks for their number, `filter_blur_fragment` nobody read), `ui-chain-slot`, `ui-chain-level`, `ui-chain-turn`.
- **Zero outside the picture** is in the function's own sampler (clamp to zero, nearest level), which stays as it is.
- **The bar: EQUAL in shadow, bit for bit against Vulkan's level.** It counts only for n of 2 or more, and only if the pass changed the level: at n = 1 the function asks for level 0 of a picture that has only that, which shows nothing new. At n = 2 it asks for level 1 of a picture with one level and has to get the last there is; the API says so, nobody measured it here. One DIFFERENT at n of 2 or more ends the way by plain pictures until it is explained.
- **How many:** at least one EQUAL at every n the run shows, 20 in all, no DIFFERENT. Then the next step may be planned: the level before as a picture of our own.
- **What it does not show:** that several levels in a row are right when each is ours (here every level read is Vulkan's), and nothing of time.
- **Run with** `SMELT_UI_MIPS=1`, so that only such passes are drawn once a clearing pass came out equal, and with iDroid's hook that copies every level. All of them use one pipeline: if its grab is lost, the run shows none.

## Where a turn's 8 ms go (2026-12-24, from the logs that are there)

Read off step4d (100 real turns) and step4e (39), `hybrid/sources/cpusplit.py`. All are 780x1740 into slots used before; no real turn was the first job of its slot. Microseconds, median / 90th percentile. Vulkan is held from the end of `comes` to that of `ends`.

| part | step4d, 16 draws, n = 100 | step4e, 3 draws, n = 39 | what it is |
|---|---|---|---|
| copies | 687 / 1,325 | 288 / 2,859 | the pass's buffers read out of iOS's pages |
| prepare | 35 / 68 | 16 / 35 | |
| build + finish | 962 / 1,848 | 198 / 864 | the job made |
| check | 844 / 1,572 | 115 / 1,186 | every address and word of it looked at once more |
| slot | 880 / 1,807 | 295 / 1,158 | **not explained**, see below |
| write | 275 / 480 | 136 / 330 | the words that differ into the slot's memory |
| bring + after | 177 / 283 | 89 / 183 | |
| ask | 1,097 / 1,663 | 459 / 1,938 | iOS's image mapped, 21,681 words of it read, unmapped |
| kick | 781 / 1,103 | 844 / 3,669 | of it 680 / 946 the kernel's call |
| GPU | 554 / 829 | 1,960 / 3,974 | from the kick's return to our waking |
| invalidate | 107 / 152 | 62 / 169 | |
| look | 965 / 1,553 | 529 / 3,203 | the same words again |
| ends | 351 / 776 | 333 / 6,027 | |
| **held** | **8,693 / 14,421** | **8,868 / 19,354** | |

- Medians of parts do not add up to the median of the whole. The sums of single rows do.
- **The largest cause is not in the table: the thread is cold.** The same pass (same functions, 16 draws, 780x1740) ran 97 times dry in step3j, one turn every 11 ms, and 95 times for real in step4d, one every 99 ms. Same steps of the same code: build 569 against 953, check 279 against 858, ask 338 against 1,112, bring 80 against 172, copies 488 against 697 (medians; first warm, then cold). Within step4d one step of the same work differs 7 times from pass to pass (build 247 to 1,801 us).
  Whether that is a slow core, a low clock or cold caches **the logs do not say**: a turn's line has neither the thread's own time nor its faults nor its core. Jobs by copies have them: there the thread was on all eight cores, 24 % (median, step3j) and 0 to 9 % (step4d, step4e) of the wall time off the CPU, 20 to 4,000 faults, but those are 9 to 16 jobs of a run, and more than half of them first jobs of a slot.
- **First job of a slot:** not measured for a real turn (none was one). By copies: 11 to 14 ms more for the new slot, and 4 to 9 ms for writing it. Slots stay, so it is paid once for each.
- **slot, 880 us:** by the times at which the turn was asked for, 804 of them lie between the first asking and the slot found. In jobs by copies the same lap is 2 to 22 us. In between are the counting, a line for the log, and the search for a slot that takes the job. Which one, the logs do not say.
- **The lines that would say it:** `faults`, `cpu-us` and `core` in a turn's line, from the end of `comes` to that of `ends`; and a lap `counted` after the counting. Both are in now.

**The three largest parts, what would remove them, and how much at most** (they overlap: warm, the second and third are smaller)

1. **The cold thread: at most 2.8 ms.** The sum of what the warm run saves in the steps both have (2.1), and the same share of the look after (0.7; the dry runs' look does more, so it is not measured). Without `slot`, which cannot be compared. Remedy: the thread kept off the small cores and at a higher priority (`SMELT_UI_CPU=1` exists, but the turns' way never came to it: corrected now), or turns so frequent that it stays warm. When every pass is a turn it is warm by itself, so part of this is the test's, not the way's. Only the phone can show it.
2. **The two looks at iOS's image: at most 2.1 ms** (both together 2,069 / 3,070 in step4d), some 0.7 warm (the first one measured, the second taken as equal). Each maps 5.4 MB, touches every page of it, and unmaps. Remedy: the map kept for as long as the image lives; what of it is mapping and what is reading the logs do not say. The look itself stays: it is what notices a dropped job.
3. **Making and checking the job: at most 1.8 ms** (together 1,769 / 3,387), 0.9 warm. Remedy without building ahead: fewer copies on the way. This is what the Mac can prove, so it comes first.

**`SMELT_UI_FAST=1`, off by default; expected before it was measured:** what is compared is compared where it lies instead of read into a vector first; what is written is not gathered first; the buffer for a word is found by its address instead of one after the other; two draws of the same two pipelines are compared once. Same job, same checks. **Expected on the Mac** (release, recorded passes of 8 draws and more, pictures outside the job): check 50 % shorter, build 30 %. **On the phone, if the same shares hold:** 0.7 ms of the 8.7 cold, 0.35 warm. That alone is not the way to 8.3 ms a frame.

**Measured on the Mac** (release, 29 recorded passes of 12 to 43 draws, the two ways in turns of 4 s, last three of four rounds; medians): build 507 to 302 us, 40 % shorter; check 239 to 148, 38 %; both together 747 to 452, 40 %. So the build saved more than expected and the check less. 298 jobs as a session makes them and 298 whole ones are the same in every word, command and count, and in the list of what was written, by which a slot knows what to compare (`fewer_copies_make_the_same_jobs`).
**For the phone, not measured there:** 40 % of making and checking would be 0.7 ms of a cold turn (1,769 us) and 0.35 of a warm one. The Mac's memory and caches are another's, so the share may be another too.

**joint4 against joint1, written before either ran.** Shadow, by copies: there `build` and `check` are the same code as in a turn, but `build` also carries every texture through the job, which a turn does not. So the runs can show that the switch gains on the phone and by what share, not how much a turn becomes shorter.
- *What is compared* (`hybrid/sources/fastcmp.py joint1 joint4`): the thread's own time over making and checking (`cpu-us`), and the laps `build` and `check`; each pass against the same one of the other run (functions, size, number of draws), later jobs of a slot with under 100 faults, at least 4 jobs in each run; the median of the passes' ratios.
- *How far two runs without a difference lie apart:* set6, set7 and planes2 against each other 0.98 to 1.06, planes3 against set7 1.06, with 7 to 16 such passes; planes3 against planes2 1.26 with only 3.
- *Expected:* `cpu-us` 0.65, between 0.60 and 0.75; `build` 0.60, `check` 0.62, as on the Mac.
- *No gain:* a median over 0.90. Between 0.75 and 0.90: a gain, but the Mac's share does not hold. **Says nothing** with fewer than 7 such passes, or if the phone was hotter or slower in one run (`SMELT_GPU_CLOCK` tells only the GPU's side).
- All other laps should be as they were: `slot`, `write`, `kick`, `gpu`. If `write` grows, the list of what was written is not what it was, and that would be a fault.
- The pictures decide first: one DIFFERENT in joint4 that joint1 does not have, and the switch stays off whatever it gains.

**Seen on the way, not begun:** iOS binds rings of 128 and 256 KB, and a job brings them whole, 260 to 650 KB in the recorded jobs of these runs, of which some 65 KB are new to the slot. They are gone through three times: out of iOS's pages (`copies`, 687 us cold), into the job (part of `build`), against the slot's copy (`write`, 275). Going through them once would touch all three laps, some 1 ms cold at most. It changes what the check looks at, so it needs a design of its own first.

## The shape that fits a frame (2026-12-24, before any code)

**The goal.** 120 frames a second leave 8.3 ms. With one pass after the other that is 1.1 ms a pass at home (7.2 passes a frame) and **0.4 ms in Settings (21)**, waiting for the GPU included. The recording run1 has 6.9 passes a present. Today's 8.7 ms are twenty times too much, so what counts is not what a part saves but whether it can come under 0.4 at all.

**What each part can become** (warm figures from step3j, where nothing else is said)

| part | warm now | can it fit | by which shape |
|---|---|---|---|
| copies, and again in build and write | 488, + some of 580, + 240 | no: 260 to 650 KB go by three times | iOS's buffers in place (1) |
| make + check | 850 for 16 draws; on the Mac 40 % less with SMELT_UI_FAST | no | last job kept, its differences written (2) |
| slot | unknown | yes, 2 to 22 in jobs by copies | first the new lap `counted` |
| looks, both | 340 + about as much | not needed in the pass's time | step A: late, by the GPU (3) |
| kick | 519 | **yes: 13 to 40 while the GPU is awake** | kicks without waiting (4) |
| GPU's end waited for | 554 (step4d) | no: a frame's passes would run one by one with gaps | one wait a frame (4) |

**1. iOS's buffers in place.** *Known:* gpu-host keeps every buffer of iOS's in one shared memory, and the GPU has read such memory through a wrap of ours on the phone (`guestmem.rs`, MEMSHARE-NOTES 6). iOS binds the same few rings pass after pass. *Supposed:* that they stay wrapped for long; that what the wrap costs is paid once; that the CPU's caches need no cleaning of ours before a kick, or little. The check could then no longer look at an index before the job is sent and be sure that it is the one the GPU will read. Vulkan has the same condition, but its robustness is not ours. *Counted in run1* (`hybrid/sources/buffers.py`): in 3,121 presents iOS binds 72 different buffers for its render passes, 1 a pass at the median (2 at 90 %), 4 a present, and the 20 most used are 98.5 % of all uses. They are its rings of 128 and 256 KB. So a few wraps, made once, would do. *Decides the rest,* on the phone, iOS off: one job of ours whose vertices and constants lie in wrapped memory, against the same job with copies.

**2. Last frame's job kept.** *Known,* from all 21,563 passes with draws of run1 (`hybrid/sources/repeats.py`, against the last 64 passes, some nine frames; Metal's fences left out, for they mean nothing to us):

| the pass is an earlier one again | passes | draws |
|---|---|---|
| the same calls to the word | 25.8 % | 14.9 % |
| but for where in the buffers | 18.8 % | 17.8 % |
| and for which textures | 34.3 % | 11.1 % |
| and for scissors and viewport | 11.6 % | 17.1 % |
| the same pipelines and number of draws only | 1.0 % | 2.7 % |
| none of these | 8.5 % | 36.3 % |

So **90.5 % of the passes need no new layout**: what differs are words that `multi::build` marks as the draw's own (`Origin::Draw`). The new 8.5 % are the large ones, a third of all draws, and are built as today. Against the last 8 passes it is 56 %, so more than a frame's have to be kept (how many: "The kept job", below). What the buffers hold was not looked at; without shape 1 it still has to be copied. *Supposed:* that patching costs tens of microseconds. *Decides it, on the Mac:* the pairs of recorded passes that are each other again, patched and built anew, word for word (the proof asked for), and the time of both.

**3. No looks in the pass's time.** They are the test's, not the driver's. By stages: (a) now, both looks at every pass; (b) a pipeline whose passes were right in place 20 times in a row with both looks goes on without the CPU's look before the kick, and begins again at zero when one of its passes comes out different or is refused in between; (c) in step A none is in the held time at all: the GPU copies the places before and after, and the comparison comes after the frame. Decided earlier and unchanged: at first every pass gets the late look; it becomes a sample only after the 500 and a long run without one dropped pass, never none. The 20 of (b) is a choice (agreed 2026-12-24), not a measured number.

**4. Kicks without waiting, one wait a frame.** *Known:*
- The vendor's driver kicks **once for each render**: 355 capture logs, 369 kicks. The 14 with several renders (2 to 5) have as many kicks, on one render context, with two render data sets in turns, no check fence between them, no other call to the kernel between two, and a fence for the geometry only at the last. So there is no kick of several passes to be found there, and none is needed.
- The kick is not dear, waking the GPU is. In 480 kicks of our bursts: 29 and 40 us (medians) when nothing of ours had run for under 0.5 and 1 ms, 467 to 606 after longer. In vkw3 the first of six kicks took 2,084 us, the other five 11 to 15. The 8,776 kicks of all sessions fall into the same two heaps.
- 21 kicks would then be some 0.3 to 0.8 ms a frame.
- Several of our jobs under way at once ran right hundreds of times (bursts, all equal). With each job made and checked anew that took 692 / 1,492 / 3,674 us a job (10 %, median, 90 %; three at once; iOS beside it): already below today's 8 ms, still above the goal.
*Supposed:* that Vulkan bears it when several passes in a row are ours, each waiting for the one before by the GPU's order alone. *Decides it:* vkl4 for the long wait, then step A.

**5. Building while Vulkan still works on the frame before.** *Known:* the calls of a pass are there when its encoder ends; what its buffers hold only after the commit. *Supposed:* that this leaves 1 to 3 ms (`comes`: 689 / 2,989 in step4d). With shapes 1 and 2 there is little left to build ahead, so it comes last, and perhaps not at all.

**The sum, if every supposition holds:** patch and check some 50 to 100 us, kick 13 to 40, nothing else in the pass's time: **0.1 to 0.2 ms a pass, 2 to 4 ms in Settings.** That fits. Without shape 1 the copies alone (some 0.5 to 1 ms a pass) do not. Without shape 4 nothing does.

**Order I propose:** 2 on the Mac first, for it is provable there and needs nothing of anybody; 1's count from the recording beside it; then 1's job with iOS off; 4 comes with step A.

**The cold thread, one run in parts,** plain, `SMELT_UI_CPU=1`, `SMELT_UI_HINT=1`, plain again (else the phone's warming up looks like a gain); each a switch and each for our own thread alone: `SMELT_UI_CPU=1` (off the slowest cores, nice -8) answers a slow core; `SMELT_UI_HINT=1` (a session of Android's performance hints with this one thread, which is told what each turn took) answers a low clock; the plain parts have neither, and show with `cpu-us`, `faults` and `core` what it was. Cold caches would show as neither helping while `cpu-us` stays near the wall time: against them only turns in every frame help. iDroid already has such a session for all its threads, but takes at most 32 of them, and step4d's log says 32: whether ours was among them is not known.

### The kept job: rules and figures, written before the code

**How many** (run1, `hybrid/sources/kept.py`; a shape = the pass's calls but for places in buffers, textures, scissors and viewport; the shapes used last are kept):

| shapes kept | 4 | 8 | 16 | 32 | 64 | 128 | 256 |
|---|---|---|---|---|---|---|---|
| of the passes | 44.3 % | 65.2 | 84.0 | **91.7** | 92.9 | 94.6 | 94.9 |
| of the draws | 28.8 % | 38.5 | 58.1 | **63.8** | 64.9 | 70.6 | 71.2 |

32 catch nearly what 64 do. (The table above counts the last 64 *passes*; this one the last N *shapes*.) run1 has 1,079 shapes in all. It is one recording, more like home than Settings.

**Two things that are kept, and not the same number of each**
- *The template,* one for each shape, in the CPU's memory alone: the words as laid out, and where each word of a draw's own stands. The GPU never reads it, so it is never busy.
- *The place in the GPU's memory,* one for each kick under way, of any shape. 45.2 % of the repeated passes have their shape's last use in the same present, 38.6 % in the one before, so one copy for each shape would mostly be busy. A template is written into any place that is free.
- **Who says that a place is free:** the 3D fence of the kick that had it, signalled without an error, and nothing else. A place whose fence ended with an error, or never, is not used again and ends the session, as today. No free place: a new one up to a limit; at the limit the pass is refused and Vulkan draws it. A frame has some 7 passes at home and 21 in Settings, and two frames may be under way: 48 places.

**Memory.** In the recorded jobs of the step and tria runs a job has 8 to 16 KB of stream and 4 to 56 of constants for 1 to 139 draws, 36 to 60 KB of texture state, and 60 to 116 KB of PDS memory, in which the programs lie too. Taken whole that is **at most 190 KB a place up to 34 draws, 240 at 139**. Programs (up to 308 KB more) and the driver's own memory are one for all. So 48 places are 9 to 12 MB at most, 32 templates 6 to 8. How much of the PDS memory is the draws' own the dumps do not say apart; it can only be less. Today's slot holds up to 128 MB.
Whether the GPU's working memory (parameter lists, render data sets) can be one for all places: the vendor uses two render data sets in turns on one context for renders in a row. Seen in 14 captures, never tried by us.

**The check, as a rule.** *Once for a shape* what no pass can change: that the programs are where and what they were placed as (their print), the layout and its pointers among each other, the pipelines' blocks, the term block, the record, the commands. *At every patch, for every word written:* it is one of the template's marked words and no other; a pushed address and its length lie in the buffer named, and that is mapped; no index or vertex count reaches past its buffer; a texture's entry is made anew from the texture and its memory is mapped; sampler entries are there; scissor inside the target, their number as in the template; viewport inside the target; clear words and target state are this target's. A pass that has a word to change that is not marked is not patched but built. **In the tests the patched job must pass the FULL check of today, always, and be word for word the one built anew.** On the phone, in shadow, both are made and compared for the first 20 patches of every shape and at every power of two after them.

**Figures, set before.** Measured on the Mac, release, warm, pictures outside, on the recorded passes that are each other again:
- expected: a patch with its check takes 1/8 of making and checking anew with SMELT_UI_FAST;
- **dead if it takes more than 1/3.** Then the layout is not the cost, and the shape is given up;
- expected share caught: at least 90 % of the passes with 32 shapes (that is counted, not yet shown to patch); dead under 70 %, for then the built ones alone fill the frame;
- the copying of iOS's buffers is timed apart: it is shape 1's, not this one's.
On the phone nothing follows from these figures but that it is worth a run.

**Measured** (2026-12-24, Mac, release, both with SMELT_UI_FAST; 29 recorded passes of 12 to 43 draws, with every place in every buffer moved on, half the scissors and viewports, the counts and all textures changed, 96 words written at the median, 463 at most; `platform/src/uipass/keep.rs`, three rounds of 5 s):

| | median, by round | 90 % |
|---|---|---|
| made and checked anew | 487, 609, 609 us | 663 to 737 |
| patched, with the patch's own checks | 47, 57, 58 us | 65 to 73 |
| patched, and the bytes of the pass's buffers copied | 160, 182, 186 us | 190 to 219 |

**A patch takes 1/10**; 1/8 was expected, over 1/3 would have been the end. The copying is twice the patch: shape 1's part. 1,982 patched jobs are word for word the ones built anew, in memory, commands and all they say of themselves, and each passed today's full check: 1,937 of passes made alike on purpose and 45 of 138 recorded pairs. The other 93 pairs were refused, 53 for another target, clear colour or number of something, 38 for a buffer of another length (a grab's buffers end where the pass stops reading, a ring's do not), 2 for another pipeline.
*Not shown:* the share caught in a live run (the 91.7 % are of the calls alone; a pass that clears to another colour is refused today, and `repeats.py` does not look at that); the writing into the GPU's memory; several kicks under way. Nothing calls it yet.

**The refused ones looked at** (2026-12-24, second step). A clear colour is four words behind the term block, marked and written like a draw's own. A buffer of another length moves what lies behind it: all that goes through the job is then laid anew and every word that names it follows, by the same rule as before. The pass's own size is in no word but by the target's. Refused stay another target size, format or load action, another pipeline, another number of buffers, textures or samplers, depth, lines, points and texels in blocks. The first pairs also took passes of other pipelines for "like": with the same pipelines there are 128, and **123 are patched**; 5 have another number of buffers. 2,358 patched jobs, all word for word the ones built anew and through the full check.

*The share again, as an estimate from run1's calls* (`hybrid/sources/kept3.py`; shapes now also differ by where scissor and viewport turn, load and store action, target size and format, number of textures and buffers):

| shapes kept | 16 | 32 | 64 |
|---|---|---|---|
| passes, by the calls alone | 84.0 % | 91.7 | 92.9 |
| and by where scissor and viewport turn, load and store | 79.2 | 90.8 | 92.2 |
| **and by the target's size and format** | 60.3 | **80.6** | 83.9 |
| draws, the last line | 46.8 | 60.4 | 62.5 |

So over the 70 % for passes and under the 90 % I expected; by draws 60 %, for the passes with many draws repeat least. The numbers of textures and buffers cost nothing (the same calls bring the same numbers). The target's size costs 10 points: what of it is in the words is the next thing to look at, if the share turns out to matter. Whether the live passes behave like run1's calls is not shown.

**The draws outside the kept shapes** (run1, `hybrid/sources/parts.py`; a shape here also lets the counts of indices and instances change, as the patch does; 32 kept: 85.8 % of passes, 63.1 % of draws):

| passes of | all | draws in them | missed passes | missed draws | of the size's draws |
|---|---|---|---|---|---|
| 1 to 3 draws | 16,054 | 20,026 | 1,874 | 2,837 | 14 % |
| 4 to 15 | 2,557 | 20,603 | 420 | 3,429 | 17 % |
| 16 to 63 | 1,779 | 35,095 | 198 | 6,005 | 17 % |
| **64 to 255** | 1,173 | 116,341 | **561** | **58,676** | **50 %** |

So it is as supposed: every second of the large passes, 561 of them, holds 83 % of the missed draws. They are not new, though: of the draws in passes whose row of draws no kept shape has, **82 % lie in runs of 8 or more that one of the kept shapes has too** (87 % for runs of 4, 73 % for 16, 64 % for 32), and 58 % are the beginning and the end of the nearest one alone, with something put in or taken out between. 64 kept shapes change little (86 and 62 %).
*What it is worth at most:* with runs of 8 some 93 % of all draws would be kept ones, with beginning and end alone some 84 %, against 63 % now. *What it costs, not known:* behind the place where a draw was put in or taken out everything stands elsewhere, so each later draw also gets its pointers anew (state, record, PDS data, constants: about ten words a draw, by reading `multi::build`), and where a run begins, the state block must be built, because it says what changed since the draw before. It is therefore dearer than a patch; whether it is under half of making anew must be measured first.

### One frame: where we stand (2026-12-24)

A pass of ours in Vulkan's stead, microseconds. **P** measured on the phone, **M** measured on the Mac as a ratio and laid on the phone's figure, **S** supposed.

| part | as step4d ran (P, median of 100) | thread kept warm (P, passes 11 ms apart) | as the shapes hope |
|---|---|---|---|
| make and check | 1,806 | 848 | 510 with FAST (M), 235 with kept jobs (S: 46 % of it) |
| copy iOS's buffers and what else is copied | 687 | 488 | 40, a clean instead (S) |
| slot, write | 1,155 | not told apart | 60 (S) |
| bring, wait for the one before | 177 | 80 | 80 |
| ask | 1,097 | 338 | 0, built ahead (S) |
| kick | 781 | 30 to 40, if the GPU is awake (P); the first of a frame 470 to 610 (P) | 35 |
| looks and end | 1,316 | not told apart | 0 on most passes (S) |
| **the CPU's, a pass** | **about 7,000** | | **about 450** |
| the GPU's, a pass | 554 | | 554 |

**The GPU's figures here are too high for small passes.** All of them come from jobs whose target is the full size. A small pass that clears pays for all of those tiles in a shadow run (some 270 to 600 us of 3D), and half of iOS's passes are that small. The 554 may stand only for passes of the full size.

| a frame at 120 Hz has 8,300 | passes | as step4d ran | the CPU as hoped, with one first kick of 550 | the GPU at 554 a pass |
|---|---|---|---|---|
| home | 7.2 | 63 ms (8.7 a pass held) | 3.8 ms | 4.0 ms |
| Settings | 21 | 183 ms | **10.0 ms** | **11.6 ms** |

Home would fit, if everything supposed comes true and the GPU works while the CPU makes the next pass. Settings would not, by either column (but see step3k below: the vendor's own 6.8 ms there). The GPU's 554 is the median of turns, not of the passes of Settings, and at whatever clock the phone had: what the vendor's driver needs for the same passes has to be measured before anything is said about Settings. These sums leave out what stays with Vulkan.

**Runs of draws, by the simplest way first (written before it ran, 2026-12-24).** A pass whose row of draws no kept shape has could keep the runs it shares and move them. But the kept job's memory can also take a whole new row: programs, base, regions, samplers' pages and constants stay, and the stream, the state, the constants and what names them are laid anew by the very code that lays them today (`Kept::relay`). It needs no run to be found, takes any pass with the same target whose pipelines are placed, and is the upper bound of what moving runs could cost. *Measured as before,* Mac, release, warm, the same 29 passes, against making and checking anew with FAST. *Expected:* laying 30 %, with today's whole check 60 to 65 %. **Dead over 50 %,** the check included that the phone would do. So with the whole check I expect it to fail; then the question is what of the check may be done once for the memory (that no buffer lies over another, that the programs are what was placed) and what each time (the stream read back, every address, the pass's words). *The proof:* word for word the job built anew, each through today's full check.

*It ran and is dead* (three rounds, medians; the Mac was busy, the ratios are of one round each): anew, made and checked, 715, 897 and 890 us; laid anew in a kept job 533, 747 and 757, and the check 197, 244 and 243: **102 to 112 %.** It was right: 148 jobs, 113 with another number of draws or pipelines, word for word and through the full check. So with FAST the programs, the base and the pages cost next to nothing any more, and keeping them saves nothing. The code is not in the tree.
*Where making and checking spend their time now* (profile, 8 s, of one job in 954 samples): 355 the bytes of the pass's buffers into the job, half of it zeros behind them; 229 the check, a third of that reading the stream back; some 100 `multi::build`, some 60 the draws; the rest spread. **The first is an artefact here:** the recorded passes have a buffer for each place a draw names, some 150 with two pages each, a live pass 3 to 5. No single place stands out. One thing outside the job does: a pass's description has its pipelines by value, and each brought the process's three sampler arrays along, page by page. They are shared now. That was in the live lap `copies`, too.

**Behind its switch: `SMELT_UI_KEEP=1`** (`platform/src/uikeep.rs`, written before it was measured). The places are the session's slots: a kept job is written into whichever is free, and is busy nowhere itself. A slot looks only where jobs say that they wrote; a kept job brings the list of its making, and what a patch writes lies in it. A shape is kept when it comes for the second time (a copy of its job), 32 of them or 64 MB. The first 20 patches of a shape and every power of two are held against the job made anew, which passes the whole check; the first difference ends the keeping in the process. *Not patched yet:* passes with programs of ours, depth, lines, points, ASTC (two planes: since 2027-01-01, end of this file). *Expected, Mac, release:* 15 to 25 % of making and checking anew, the bytes of the pass's buffers and the pictures' places included.

### Buffers in place, on paper

- **Who may write while the GPU reads.** By Metal's rule the app must not change a buffer's bytes that a command buffer uses until that has completed. iOS's rings follow that rule, or its own pictures would break. But "completed" is what iDroid tells iOS. So a job of ours that reads in place must be over before iDroid reports the command buffer as completed: today it is, for Vulkan waits for our turn; in step A it is, for Vulkan's own submit waits for our fence. A pass drawn BESIDE Vulkan (shadow, by copies) has no such order and may not read in place.
- **What we check would no longer be what the GPU reads.** Indices are read by the check to hold them to the vertex buffer's length. In place, iOS's CPU could change them after the check (it must not, but it can). Vulkan has that risk too, only the reach differs: our kick has no robustness of the vendor's driver around it. An index past the end reads what is mapped behind the buffer, or faults. The case to test first, iOS off, is a wrapped buffer whose end is the end of the mapping.
- **Caches.** Measured: what the GPU writes the CPU does not see without an invalidate. We only read iOS's buffers, so that is not our case; whether the CPU's writes must be cleaned before the GPU reads them was never tested (MEMSHARE-NOTES 6). If they must, 130 KB for each pass is a cost of its own.
- **What a wrap costs and how long it lives.** Pages are pinned when wrapped. 200 wraps of 11 MiB one after the other worked without a leak (PX4), and a fill into 64 KiB; what one takes is not written down. It would be made once for each block of memory iOS's buffers come from, and ended when iDroid lets the memory go; iDroid would have to tell us that, which today it does for textures only.
- **Order of experiments, all with iOS off:** (1) time and success of wrapping 256 KB and 4 MB; (2) one recorded job with its data in wrapped memory instead of the job's, EQUAL with and without a clean before the kick; (3) the same job twice, the CPU having written the ring anew in between.
- **What iDroid's word "bytes final" does not cover** (aac's diff C): a buffer over the pages of a shared picture that a pass draws into. Such a pass counts as writing no buffer.
  *Searched* in run1 by block and byte (all 21,563 passes with draws; a buffer counts from the offset it is bound at to its end): the 69 buffers that stand for a surface, the 78 ranges under textures that passes draw into and the 73 that copies write meet none of the 7,465 ranges draws read. The recording does not say which pages of iOS's a block lies over, so two blocks over the same pages would not be seen. The phone's runs (step3k, fresh2) hold no address of a buffer at all.
  *By reading iDroid* (`surface_cache.rs`): the picture has memory of its own. Its texels reach iOS's pages by a copy, mostly a blit into a buffer, which counts; but where a surface is read back (`SyncLanding`) the CPU copies them on a thread of the caches' own, begun when the command buffer completed, so the `Writer` may be gone by then.
  *Therefore* `turn::apart`: until iDroid says of a buffer that no shared picture lies in its pages, neither way takes the pass, by the name `buffer-maybe-picture` in the job's line. iDroid says it with aac's diff D (2026-12-25, read here): surely none for memory of a buffer's own and for a block granted to one process; a surface's for `BUFFER_OVER_SURFACE_PAGES` and for whatever iOS makes a surface's texture over; not known for the app's own pages. Without D that is every pass, so both switches do nothing in a library.

### step3k: which targets are not shared, in Settings (2026-12-24, dry, home and then 160 s of Settings; 312,644 passes seen, 15,452 pictures for the display)

| target of the pass | passes | share | for each picture | pixels |
|---|---|---|---|---|
| shared today (an IOSurface or the like) | 78,489 | 25 % | 5.1 | not counted |
| the display's drawable (RGBA8, 780x1740) | 15,452 | 5 % | 1.0 | 20,971 M |
| a texture of a heap, alone at its bytes | 64,542 | 21 % | 4.2 | 117 M |
| **a texture of a heap whose bytes other textures have too** | **154,135** | **49 %** | **10.0** | 3,000 M |
| others | 26 | | | 9 M |

So 70 % of the passes draw into heaps, and they are small: together 15 % of the drawables' pixels. The 24 commonest kinds of 371 are blur chains (levels 512x224 to 16x7, 104x32 to 26x8, 68x72 to 8x9), 178x208 and 126x126; into a level after the first go at least 41 % of all passes. Sharing the plain heap textures would reach 21 % more; for the 49 % the memory itself has to be shared, with all textures that lie in it.

*It ran* (Mac, release, 29 recorded passes, 3 rounds each way turn about, medians): 91, 91 and 91 us against 401, 379 and 432: **21 to 24 %**, at 90 % of the jobs 188 to 203 against 450 to 539. As expected. 202 jobs through two slots came out as those made anew, 105 of 190 patches held against one. Not on the phone yet.

**Switches turned about inside one run** (`platform/src/ways.rs`). joint4 (FAST=1) against joint1: 612 of 612 EQUAL, but every step was 1.1 to 2.1 times slower, those the switch does not touch, too (the battery stood at 43.3 C); and joint3c against joint1, with the same settings, 0.84. So two runs decide nothing here. `SMELT_UI_FAST=2` and `SMELT_UI_KEEP=2` give each job the one way or the other by a hash of its number (not every other one: a screen's passes come in a fixed order), `SMELT_UI_CPU=2` and `SMELT_UI_HINT=2` in blocks of 4 s, off, on, on, off. The job's line says `with-fast=0` or `1`; `hybrid/sources/waycmp.py RUN fast` holds each shape against itself and shows the steps no switch touches: they must come out at 1.0, or the comparison is no good.
*What it cannot tell:* one way may leave something for the other. A job without FAST or KEEP leaves the slot and the caches as they are for the next with it.

**The vendor's driver on the same page** (iDroid's own line a second, `hybrid/sources/gpushare.py step3k`; Vulkan drew every pass): in the 112 seconds at 90 pictures or more 24.5 render passes and 176 draws a picture, **6.8 ms of the GPU a picture** (90 %: 7.8), 284 us a pass (262 to 311). The clock went from 396 to 1,094 MHz, 640 at the mean. So the GPU has some 1.5 ms left of 8.3 even without us. The figure is the length of the command buffers: one that waits is counted as busy, and passes are not told apart. Our 554 us are of passes of the full size only.

**Why Settings stood still** (139 lines STANDSTILL, all but a few from pass 20,000 on, which is Settings; the longest 104,488 passes without a submit). In the first 20,000 passes, home, 249 were drawn in turns. In the 290,000 after that 34 were:
- 1,470 turns were given back at once because a source had changed since its copy was kept, 1,137 of them for one and the same texture. iOS draws that picture anew for every frame, so a copy kept from the frame before is always stale. Held: 0.4 ms at the median. *What would help:* the copy recorded in the hand-over's own segment, ahead of the turn's signal (`encode_turn_before` refuses a copy recorded behind the pass; by reading, nothing speaks against the other place).
- 13,674 passes, almost one for each picture, have 2,210 triangles; the switch allows 1,000. **The bound in iOS's own image** (2026-12-24, about 14:40, the user's word as the coordinator passed it on: "iosun kendi resminde de yükselt"): `SMELT_UI_INTO_TRIANGLES` may be 4,000 for `into`, too; more is asked anew. First a dry run whose DRY lines for passes of 1,000 to 4,000 triangles are EQUAL. Unset it stays 1,000.
  *What speaks against it, by reading:* nothing new. The turns' jobs have no memory behind a partial render, just as the shadow's have none, so a pass that filled the parameter memory would store to unmapped addresses: a fault or a hang, dry or not. What keeps us from there is the same check in both ways (`uipass::Load::fits`, over 1,000 triangles: at most 912,261 bytes of corners, under half of what is there before it first grows; iOS's largest pass has 621,696). Only the tiles' lists are not in that sum: their bytes for each entry are not known, and 2.2 million tiles in the draws' scissors are the most that came out equal.
- 12,442 passes waited for a proof by copies, which the two reasons above keep them from.

**Repeated passes** (294 that we drew, all of the full size, most of them at home): 44 % are the last one of their kind again, 47 % one of the last four, and of those the buffers are as long. Of the other 156 some 76 differ by where in a buffer, texture or scissor alone, which a kept job takes; 80 by pipelines or the number of draws. That makes about 73 %, of few passes and only of those that got a turn.

**For `into` 500:** 245 of 245 dry ones and 315 of 315 submits EQUAL, no hole, no fault. The longest hold, 131 ms, was a dry one, which draws each pass twice and compares; less the first of the two the dry holds are 34 ms, against 8.7 in step4d's `into`, at the median. 500 will not come together in Settings.

### Buffers in place, on the phone (hostbuf, 2026-12-24, iOS off, 396 MHz; bars written before)

- **The GPU reads memory of ours that we wrapped right,** 12 of 12 pictures of 139 draws, and as fast: 1,958 and 1,965 us against 1,936 and 1,943 from the job's own memory (1.01).
- **The CPU's writes must be cleaned:** left out, the first picture was wrong in every one of the 1,100,418 pixels the pass draws: the GPU saw the zeros from before.
- **Costs:** a wrap of 256 KB 15 us, of 4 MB 156, of 16 MB 755, its end about half; a clean by the CPU's own instruction 3.9 us for 64 KB, 7.6 for 128, 47.5 for 1 MB, by the kernel's call 2.2 to 2.5 times that; a copy into the job's memory 10.9, 21.5 and 166.
- **Weighed,** since 0.35 lies between the bars of 1/3 and 2/3: step3k says what a pass's buffers hold anew against the same pass before: 58 to 64 KB of 262 to 393 KB at the median for the two common kinds, 26 of 655 and 102 of 524 for two others. Nobody tells us which bytes; to compare them took 184 to 346 us, so all that the pass reads must be cleaned: 393 KB some 20 us against some 65 for the copy. The live lap `copies` is 488 us on a warm thread, eight times what the copying of so many bytes takes here: see "What `copies` is", below. In place takes away only the bytes' part. **Worth it, by hand; the kernel's call is not needed.**

### What `copies` is (by reading, 2026-12-24)

In a turn it holds three things: each buffer of the pass, whole, into memory of its own (`turn::buffers`; no lock, no search); the pass's description, for which every pipeline and draw is cloned; and, until now, **for each picture of iOS's that the pass samples in place, a block of zeros as large as the picture** (`turn::textures`). Nobody read them. A picture of the full size is 5.4 MB, and there was one for each such picture. Android's allocator gives a freed block of that size back and fills it with zeros first, as far as I know it; at some 12 GB/s that would be 450 us a picture. It fits that there were no page faults, and that the lap grew from 505 us (step4d) to 1,188 (step3k, Settings). It is not shown.
**The description was no small part either** (measured on the Mac, 29 recorded passes, 6 pipelines at the median): each pipeline brought the process's three sampler arrays along by value, 192 KB each, so 1.15 MB a pass, 92 to 95 us of copying there. They are shared since; the pipelines' clones cost 4 us now. A pass of Settings has up to 16 pipelines, 3 MB. That, too, fits what the logs show.
**Changed:** such a texture has no texels at all now, as the kept copies have had none before. If a job were to take them from its own memory after all, `uipass::image` refuses it for their number; until now it would have drawn zeros. The lap is three now: `buffers`, `textures`, and `copies` for what is left. *Expected on the phone:* `buffers` 50 to 120 us, `textures` under 10, `copies` 20 to 100. (Written before the sampler arrays were found; with them shared `copies` should be under 30.) If the sum stays over 300, the zeros were not it.

**On the phone** (fresh1, 2026-12-24, 172 dry turns with a job, passes far apart; 10 %, median, 90 %): `buffers` 160, **307**, 501 us; `textures` 4, 18, 84; `copies` 17, 52, 2,117. Together some 380 against step3k's 1,188 (not the same passes), so the zeros and the sampler arrays were the larger part. `buffers` is three to six times what I expected. Hostbuf copied 393 KB in 65 us, warm and into memory that was there; here each buffer goes into fresh memory, whose page faults are my guess. The 2 ms of `copies` at 90 % are not explained.

### Buffers in place, before the code (2026-12-24)

By the rule set beforehand (not worth it under 60 us) it is worth building. *Expected,* on a thread as cold as fresh1's: `buffers` under 60 us (the clean by hand, reading the indices); `build` some 100 less and `write` some 150 less, for the same bytes are copied once more into the job and once more into the slot. 450 to 500 us a pass in all. **Dead** if the three together save less than 200.

**What is read today, and what in place reads** (by reading, 2026-12-24; I had it wrong at first). iOS's buffers lie in pages that iDroid shares with iOS. The driver refuses to import them (51 of 51 in vtimes1), so iDroid keeps a copy of each block in memory of Vulkan's, brings it up to date at each commit (38 ms a second, 0.2 ms a commit) and writes back what the GPU changed when the command buffer has completed. `RecBuffer::bytes` reads that COPY. It is of the type that `M2V_SHARED_COHERENT` decides on: with iDroid's default it is uncached, so 0 is needed as long as we read it.
In place means iOS's own pages, a shared mapping of a file, as in hostbuf. So (1) they are not cleaned by anybody but us; (2) what the GPU wrote is not there before the command buffer has completed: in place only where iDroid said at the commit that nothing under way writes a buffer; (3) the pages stay mapped as long as the hook's buffer object is held, and iOS's release of them waits: a slot lets go after two seconds.

### The making at the commit: `SMELT_UI_EARLY=1` (2026-12-24, written before it was measured)

Needs iDroid's word at the commit (`offload::set_committed`, the agent aac's diff C; cargo feature `commit`). A job into iOS's own image, dry or not, is made as soon as its command buffer was committed and the word was "final"; only then our thread waits for Vulkan to come to the turn, takes the pictures, and asks once more right before the kick, as before. Word "not final", or none in 100 ms: as before. Only where every picture of the pass lies in shared memory: where a copy the turn brings will lie is known to us only once it is there (iDroid knows it earlier; a later step).
One pass at a time, as today: our thread takes the next one when this one is over. So it shortens each hold, and starts no second job.
*Expected* from fresh1's medians: what goes out of the hold is `buffers` 307, `textures` and `copies` 70, `prepare` and `build` with the check some 800: **1.1 to 1.2 ms of each hold on a cold thread, about half of that on a warm one.** The lead there is to use: `comes` was 3.5 ms at the median, 0.65 at 10 %; the part of it before the commit I do not know. **Dead** if the hold shrinks by less than 0.4 ms at the median, of the same shapes in one run.

**The first runs of KEEP, EARLY and RINGS** (bar frozen 2026-12-25, `$PVRSP/hybrid/sources/cpu12/BAR.txt`). KEEP alone first, by copies: a proof makes its job anew right after the patch, so each has both times. Then KEEP on, with EARLY and RINGS each turned about inside the run (`=2`, blocks of 4 s, one block out of step). The measure is not `cpu-us` a turn: in dry turns that is 50 to 85 ms, nearly all of it the test's compares. EARLY is judged by what Vulkan waited before our first submit: the hook's `held` less our `asked-to-end-us`; in fresh2 that was 1,531 us at the median. (`asked-after-us` looks like it and is not: for a job made ahead it is 0 by construction.) Two runs with nothing changed differ by 0.77 to 1.23, so nothing is compared between runs.

**A dry turn does not show that RINGS or EARLY are right by itself** (2026-12-25, by reading; cured before cpu2 ran). Its two jobs, into memory of ours and into iOS's image, come from the same bytes: both read them in place, or both were made of what was read at the commit. Wrong bytes make two wrong pictures that are alike, and Vulkan's is compared with neither. So in the first 20 dry turns of each shape in place the job for our memory is made of iDroid's copy (`uishared::into_against`, `uilive/against.rs`). The CPU looks at the bytes in place right before and right after the job in iOS's image: if they were the copy's both times, a picture that differs is ours and ends our submits; if not, nobody knows why it differs, it is said so, and RINGS (and EARLY, if the turn was made at the commit) is off for the rest of the process. Not seen: bytes that change and change back between two looks. `$PVRSP/hybrid/sources/cpu2` has the bar, the reader and the run.

**cpu1 was WRONG, and why** (2026-12-25 [phone]): "keep: OVER: patch 1 of a kept job is not the job made anew: 0x801104103c is ff6c5648, made anew ff6c5748". A texel, no field: a texture of several levels goes through a job by copies in the texture unit's own order (`uimips::place`), and a patch laid its plain rows there when their length had not changed. Two chains with as many bytes but other sides or another format were wrong too, by reading: they need another order or another room. Both the making and the patch now take a texture's texels from one place (`uipass::texels`), and what decides whether the data are laid anew knows a chain's sides and format. No recorded pass samples such a texture, so no test had seen it (`a_patched_job_has_its_chains_placed`, red before). Its time said nothing about patching either: the one shape with proofs enough was a single draw of a full-screen picture, 5.4 MB of texels through the job. The program says the time for the data apart now, and cpu1b judges the words (`$PVRSP/hybrid/sources/cpu1b`).

### What a job costs in front of its 3D, and what its 3D costs (from logs, 2026-12-24)

- **Alone,** some 350 us go from the kick's return to the TA's end, whatever the pass. **In a row** they go beside the 3D of the one before: in vkw3 the TAs of four jobs kicked together ended within 16 us of each other, the 3Ds 430 to 490 us apart.
- **The 3D goes by the tiles that are written, not by the target's size as such.** A full-size target, loaded, with no triangle in it: 43 us (hostbuf's `zeros`). Turns that load and change little: 48 us at 10 %. But a job that CLEARS the full-size target for a pass of under 1/256 of it: 273 us at 10 %, 600 at the median (587 jobs), as much as one of 1/16. In a shadow run every small pass that clears pays that; in iOS's own image it would clear its own few tiles. The package `sizes` measures those.

- **The vendor's small passes** (vtimes1, 2026-12-24, `hybrid/sources/chains.py`; 2,303 command buffers with a time for each pass). A small pass costs 226 to 254 us in a row of two to eight, whatever its size: 256 for 8x9, 268 for 64x28, 168 for 512x224. In a command buffer the passes lie end to end (the whole is 1.16 times their sum), so this is time that goes by, and nearly none of it is pixels. The same 8x9 took 12 us at the least, 64 at 10 %, 256 at the median; the clock explains a factor of 2.8 at most (396 to 1,094 MHz), so part of it is waiting: how much, these figures do not say. At 90 pictures a second and more: 24.5 passes, 7.11 ms of the GPU a picture, 292 us a pass.

**`sizes` ran** (2026-12-24 14:43, iOS off, 396 MHz throughout, 108 submits, every picture right). A job in a row, each in an address space of its own, medians: 8x9 FULL **395 us** (270 to 450 expected), 8x9 CUT **185** (30 to 100 expected), 224x112 CUT **324** (40 to 130 expected). CUT over FULL 0.47: what is cleared and stored is what a small pass pays for in a shadow run, some 210 us for 1,375 tiles. **My expectation for the cut jobs was wrong:** I had taken the 3D alone, 43 us, for the price in a row.
- **There is a floor of some 150 us a job.** 8x9 is one tile. What it is made of is not measured. (hostbuf's 43 us from a TA's end to its 3D's say nothing here: each of those jobs was waited for, so what lies between two hides in front of the TA; pointed out by the agent for the GPU's time.) Against the change of address space speaks that the vendor, in ONE address space, pays about as much: 64 us for 8x9 at 10 % and 256 at the median, at clocks up to 2.8 times ours.
- **224x112 costs 139 us more, and that is not its tiles:** 28 tiles against one, when 1,375 cost 210. Its pixels do: 25,088 of a blur, some 5.5 ns each.
- The single distances jump (2 to 515 us): two ends often come in one go. A row's sum over five is steadier: 152 to 226 us for 8x9 CUT.

**For the landing** (the bar was: up to 130 a pass it saves, at 240 nothing): a chain of six levels costs us 185 to 324 a pass, 1.1 to 1.9 ms, against the vendor's 1.4 and our 2.4 into the full size. So by the GPU's time the cut landing is worth it against our own full-size one, and no gain against the vendor. A gain needs the floor to go.

**What the floor is not** (vkrows, the vendor's driver alone, 396 MHz, by the agent for the GPU's time): the address space. His 8x9 pass in a row costs 62 us in six submits, 99 with a fence each, and from two devices in turn no more. So no second set of places is built. But his rows waited behind a long pass, and `sizes` began on an idle GPU.
**`plug` settled it** (2026-12-24, iOS off, 396 MHz, 81 submits, every picture right; eight rows counted): behind a long job of ours the same cut 8x9 job costs **58 us** (43 to 68) from the long job's end, 62 from the first of the six to the last, against the vendor's 81 and 96. Alone, on an idle GPU, 249. The 58 rest on the long job's end stamp, which may be late: its 3D took 1,640 us here and 1,310 alone in hostbuf. If all of that extra is the six small jobs', ours cost 108 (77 to 200); so 58 to 108, not surely 58 (`hybrid/sources/gputime/pluglate.py`, by the agent for the GPU's time). By the bar set before, **"our job is dearer than his" is withdrawn**, the 176 of `sizes` were the start on an idle GPU, and no figure of `sizes` is the price of a job in a busy queue. What a chain of six costs cut is open again, for its larger levels were not measured so.
**What follows:** what costs us is not the job but the gap between two: every pass that begins on an idle GPU pays some 200 us and more. A row kicked together does not. The package `row` asks how much that is for a row shaped like Settings' own.

**A wait for the pixels alone** (the same agent's find, 12 kicks of the vendor's in vkrows): where a submit waits at the pixel stages, the fence goes into the kick's `hCheckFence` of the 3D (+180) and the TA's (+176) stays -1; where it waits at every stage both are set. Ours always holds back the TA (`RenderContext::kick_after`), so a job that samples the picture before it cannot do its geometry meanwhile. Only right where the vertex stage reads nothing of the earlier job. Not written; which fence the vendor passes there (I take it for the end of the submit before) the captures do not show.

### Memory behind a partial render: `SMELT_UI_SPILL=1` (2026-12-24, asked for by the coordinator, not on the phone)

The session's jobs named an address with nothing behind it. With the switch each slot makes the vendor's buffer when it is made (its own: an address space of one connection is not another's): 32 MiB of addresses, which the kernel backs only when the firmware asks, three calls to the kernel, once. A job differs in two words of the 3D command, its image state and its store program; its kick hands the buffer over. For every pass into BGRA8 of 780x1740 or 832x1792; the vendor does it with a depth buffer (capui2 `d_780x1740`, `d_832x1792`) and without a draw (capempty `e_780x1740`), too. A job that names this memory is refused on any other path (`kickopts::homeless`).
**What nothing shows yet:** no job of ours with this buffer has drawn. The kick series of 2026-12-23 was dropped with it as without (the scissors' table was the reason), and what drew with one were the vendor's own jobs. So first with iOS off: recorded passes of ours, clearing and loading, EQUAL. And no partial render was ever seen, so no bound rests on it: 4,000 triangles stand on `Load::fits` alone.
`uireplay::cut` refuses jobs dumped with the switch on: it looks for the old address in the store program.

### vkl5, and an end to the gauge

vkl5 was NOT QUIET in the dark too, and again the gauge is at fault: since it counts from before the call, the call's own time is in it (median 1,958 us, 751 before), and its bar of 2,550 lies a mere 600 above the median. It is given up. Its 66 of 2,614 passes over 5 ms (2.5 %) have the call's own time in them and prove nothing about the GPU. **That a job of ours can break the limit of 5 ms with nothing wrong in it** rests on others: lodpic's second job, 5,968 us in the light of the lock screen, and the same job right and in time in the dark; and vkl4, where passes of Vulkan's took up to 10.4 ms from the call's return while that screen was lit, and none over 2.7 in the dark. **What it was for:** (b), whether Vulkan's queue bears to stand, the turns have shown at length: in step3k it stood 1,752 times, up to 131 ms, in turn3 300 ms, without a fault. It waits there for an event the CPU sets, not for a fence of our kernel's; with that it stood 0.8 ms in vkw3, in the right order. Longer than our limit of 5 ms it would wait for a fence of ours only after a hang; how Vulkan takes that is not shown and is part of step A's worst case. (a), whether our kick waits for Vulkan's fence, only step B needs.

### A run on the locked phone waits for the dark

The run's own preparation wakes the phone, and the GPU then draws the lock screen for some ten seconds. vkl4's list (2026-12-24): 88 passes of Vulkan's held up for 2.7 to 10.4 ms in the first 5.3 s, none of 2,767 in the 24 s after, all at 396 MHz. lodpic, sent in the light: 3D 4.3 and 5.7 ms behind the TA. lodpic2, the same program in the dark: 0.58 and 0.39 ms, but the kick call itself 5.6 and 3.3 ms, for the GPU slept. So: **every run of ours on a locked phone goes through `hybrid/sources/dark.sh` right before its first submit**; it presses no key. What is timed in the dark needs a submit before it that wakes the GPU.

### Laying a kept job: what it cost, and what is gone (2026-12-31)

`picture1c` on the phone: laying takes 7.0 ms a picture with a still screen and 9.5 with a moving one, 20 jobs; the largest part of our thread's time. By steps on the Mac (`uilive::picture::tests::a_picture_laid_over_and_over`, `SMELT_BENCH=10`, optimised, a kernel that does nothing, 6 recorded passes whose data do not change, medians of a picture): 1,140 us in all, 872 of them in comparing the words that the job said it wrote. The list had each small write on its own, it was gone through twice (the job before's and this one's, the same for a kept job), and each entry was looked up among all buffers. And for a slot, all free ones were compared with the job before it was asked which had it last.
**Changed:** a kept job's list is put in order and joined once, when it is kept (`uipool::joined`); the same list is gone through once; the slot that had the job last is asked first. No switch: the same words are compared, and some between them.
**After it:** 429 us in all, 270 of them the comparing. The making, which was not touched, came out 665 before and 507 after: so up to a quarter of the difference may be the Mac's own unrest. **Not on the phone yet**, and there data change with every picture, whose writing stays. The tool now writes these steps for each round (`picture: inside`), for the next `picture` run.

### Kept jobs with a texture of two planes (2027-01-01)

In `picture1d` 4 of 21 jobs were made anew each time, and the log names one reason: two planes, or a page of the vertices' own. The two largest passes have such a texture, 163 of the 192 draws. (Why the other two are not kept is not known.)
**Changed:** such a pass is kept. A patch writes the second entry too and lays both planes as the making does; a pass where a texture becomes one of two planes, or stops being one, is laid out otherwise and is made anew.
**Held on the Mac:** 72 patched jobs of 12 recorded passes are the ones built anew, word for word, and pass the whole check; one goes through two slots with others. No recording has such a pass: the recorded ones were given a texture of two planes and programs that fetch one constant more. 43 draws and 1280x720: 288 us patched, its bytes included, 1,476 made anew (medians). **Not on the phone yet.**

### A "picture" of the timing tool was two frames (2027-01-01)

Found by a question of an agent's (Fable 5.2), then checked in the logs. The tool takes what lies between two passes of `displayPresent`, 18 passes at least. iOS draws into two screens in turn and does not wait for the present, so two frames can lie between two of them. Around the time `picture1d` took its picture iOS sent 5 to 10 passes and 62 to 92 draws a command buffer, about one command buffer a present (`gpu-host.log`); the tool took 21 passes and 192 draws, which it had seen 3 times among 416: twice the same ten passes, into two screens, neither waiting for the other.
**So the verdicts of `picture1c` and `picture1d` are not about one frame.** Halved, which is an estimate and no measurement, `picture1d` has 6.7 ms of the GPU a frame at 396 MHz, 10 to 11 ms of our thread for the kept jobs and 5 to 6 for the new ones. `picture1c` begins with the end of one frame (pass 9 waits for nothing); how its two parts divide is not worked out.
**Not all frames are small:** later in the same run there were 24 passes and 176 to 180 draws a command buffer, at 104 to 108 frames a second, Vulkan's GPU time 6.2 to 6.5 ms each. Those are to be timed by themselves.
In run1 (an older recording, Settings): 405 screens drawn, 347 shown, 56 drawn over before they were shown.
**Cured the same day, on the Mac:** a picture goes from the first pass into one screen to the first into another, the display's pass at its end, and the most frequent of 300 is taken. 511 of run1's 512 command buffers of Settings draw into one screen and none into two. Tested with pictures that lie two between two presents, and with a layer as large as a screen. Only the tool's own tests were run for it.
**Jobs in their places, and not one address space for all** (the agent's other idea): jobs of ours in flight side by side in one address space were never tried; 21 slots were (`picture1d`). A kept job that stays in its slot and has only its changed words written (96 at the median of the recorded passes) saves the same comparing. Next, once `picture2` says what `bring` is.

### A slot is told what the last patches changed (2027-01-01)

`picture3`: of a frame's laying `write-words` is the largest part, 1.8 ms. A kept job said only where it had ever written, and its buffers were compared whole, in the patch and again in the slot.
**Changed:** a patch notes which words it changed (`Kept::changed`), and the last 8 such lists go with the job (`uipool::Since`). A slot that has this very job of up to 8 patches ago looks there and nowhere else. The first 8 jobs of a slot and every power of two are still compared whole; one word not told, and the slot trusts no list any more.
**Held on the Mac:** 148 jobs through slots of their own, 116 laid the short way, some patches skipped by the slot: at every kick the GPU's memory is that of the job made anew. With two slots for six passes the short way is never taken: each job finds another's words.
**What it saves** (`kept_jobs_laid_over_and_over`, pairs of passes as iOS recorded them, optimised, medians): writing 279 to 166 us a job. The patch itself is some 5 to 10 % dearer, for it compares now. Together about 13 %. **More is not to be had this way:** the two large passes read 1.4 and 1.7 MB, and 52 and 37 % of it lies in pieces that differ from one frame to the next. What is left is not to copy at all (`SMELT_UI_RINGS`). Not on the phone yet.

### Passes whose inputs did not change (2027-01-01)

Counted in run1, from frame 1245 on: 17,035 passes, 1,876 presents. 64 passes (0.4 %) have provably the inputs of the one before of their kind; of the 4,405 full-screen ones none, for 4,393 of them load the picture before. With the old content left out it is 3.4 %. No frame is unchanged as a whole. A result that is the same although its inputs are not cannot be seen there: the recording has no pixels of the GPU's. So nothing is built on it.
