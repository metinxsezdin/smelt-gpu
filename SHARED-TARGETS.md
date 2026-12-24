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

**Seen on the way, not begun:** iOS binds rings of 128 and 256 KB, and a job brings them whole, 260 to 650 KB in the recorded jobs of these runs, of which some 65 KB are new to the slot. They are gone through three times: out of iOS's pages (`copies`, 687 us cold), into the job (part of `build`), against the slot's copy (`write`, 275). Going through them once would touch all three laps, some 1 ms cold at most. It changes what the check looks at, so it needs a design of its own first.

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
2. **rt's own tests of heaps:** 7 are skipped on this Mac for want of llvm-as. They have to run somewhere with the changed order of the moves.
3. **HOLE:** a pass whose draws were kept from Vulkan and that got no turn.
4. **rt's own order on the phone:** the whole image from undefined, then each level from undefined and its copy. over1 showed the first with whole images over memory that others had written, land1 the second level by level (each right); the two together, as rt does them, only the first dry and then real landings show. A run of vk_land for it alone would say little more. (Corrected: it said here that over1 had no such move.)
5. **A pass that loads:** rt takes one into a run, and only the hook keeps it out. When loading passes land, the buffer must hold what they load, or rt refuses.
6. **After `Broken`** Smelt compares nothing (a846dece5ad5ac379: done, not run yet).
**The GPU's side:** at 396 MHz a job cut to 8x9 costs 185 us in a row, one of 224x112 324; the full size 395 (`sizes`). A chain of six, cut, is 1.1 to 1.9 ms against the vendor's 1.4. So landing whole rows is for the order of things, not for the GPU's time.
**The landing's rows** are the full 780 for the first dry run. After it a846dece5ad5ac379 takes rows of the pass's own width as well, width times bytes a pixel rounded up to 128, for the sizes that were captured first.
