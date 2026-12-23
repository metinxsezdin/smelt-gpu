# Review before the first run into iOS's own image (2026-12-23)

Read only: nothing was built, run or changed. Smelt at main `f3e16fc` (it moved from `4c27450` during the review; the lines below are of `f3e16fc`).
iDroid's working tree, branch `smelt-hybrid`. Branch `ui-sources` at `22ebccd`, with `sources-reims-vgpu.diff`, and the unfinished `sources/piece2`.

Paths: `P/` = `platform/src/`, `K/` = `smelt/smelt-kmd/src/`, `O/` = iDroid's `reims-vgpu-vulkan/src/`, `R/` = iDroid's `metal2vulkan-runtime/src/`.
"Shown" = the code (or a phone log) shows it. "Suspected" = a link in the chain is not proven.

## Summary

| # | Finding | How bad | Sure | Before the run? |
|---|---|---|---|---|
| A1 | A render the GPU dropped counts as "Drawn": nobody draws the pass, and the log says all is well | wrong picture that stays, silent | shown (shadow105) | **blocks** |
| A2 | The time check is not the last step before the kick: a late kick writes into an image Vulkan has taken back | wrong picture, writes beside Vulkan | path shown, timing suspected | **blocks** (small fix) |
| A3 | `instead` never ran on the phone, nor did a GPU write of ours into an AHardwareBuffer | unknown | shown (PHONE-RUNS) | **blocks**: other runs first |
| A4 | The code named for the run gives no usable `Instead` turn | the run shows nothing | shown | **blocks** the run's purpose |
| A5 | piece2: a kept copy can be taken for fresh although its texture changed | old texels, no Vulkan picture | marking shown, iOS doing it suspected | **blocks if piece2 is used** |
| B1 | "Proved equal" is keyed too coarsely, and a DIFFERENT never takes it back | wrong picture, silent | shown | fix before; one or two lines |
| B2 | A hang in a turn leaves no dump of the job | evidence lost | shown | fix before; one line |
| B3 | The thread that keeps the limit can die by a panic; then a wait has no end | iOS's GPU stands still for good | path shown, needs a failing stderr | fix before or accept |
| B4 | The log does not print every `Instead` turn, nor the sums at the end | a good and a bad run look alike | shown | fix before; a few lines |
| C1 | Refused before any kernel call, yet ended as Broken | 0.3 s pause, Smelt off | shown | can wait |
| C2 | Vulkan waits while we take the job down; a failed teardown throws a good picture away | slower; 0.3 s pause | shown | can wait |
| C3 | An interrupted `poll` counts as a hang | false alarm | shown | can wait |
| C4 | An upload or readback during a turn may name a lent image in its home layout | wrong layout or owner | path shown, iOS doing it suspected | can wait |
| C5 | A turn refused as "busy" blocks further turns for 2 s | fewer turns | shown | can wait |
| C6 | ui-sources reads the whole slot back while Vulkan waits | slower | shown | can wait: `SMELT_UI_LOOK=0` |
| D | "Shadow mode never writes into iOS's memory" is no longer true | rules | shown | the user must know |

---

## A. Before the first run

### A1. A signalled fence is taken for a drawn picture
`P/uishared.rs:246-259` (`submit`), `:390-396` (`into`); `K/transport.rs:298-311`; `P/pvrexec.rs:256-283`.

1. The turn is `Instead`. Our job is kicked, and the GPU drops the render, for example on a read of an unmapped address.
2. The fence signals in normal time. `submit` returns Ok, `held.1 = Drawn`, `End::Drawn`.
3. iDroid sets `left_out` and lets the wait go. The restore and Vulkan's pass are left out.
4. The target keeps what was there before. **Neither driver drew the pass.** The log says `DRAWN into iOS's image`.

This happened: shadow105 logged `replay-kick: ok kick_us=606 ta_us=1395 d3_us=1473` with `unwritten=1357200`, every pixel of 780x1740 (PHONE-RUNS:488; HANDOVER:351: "the GPU drops the whole
render on an unmapped read"). Until now the comparison caught this. `into` has none, and nothing in it looks at the target.

Related, in the same place: `poll` counts any event as signalled (`r == 1`; `revents` is not read). `signalled_at` reads the fence's status but answers None for anything but 1, and `render` then quietly uses
the CPU's times. So a fence that ended with an **error** also passes as success. That the PowerVR kernel sets such errors is suspected; that we would ignore them is shown.

Tried to refute: `uipass::check_beside` follows every address it knows to mapped memory, and 394 of 400 pictures in all2 were equal. So it is unlikely for a proven shape. But USC code addresses are not checked
(its own comment), a partial render would store to memory that is not there, and if it happens nobody is told.

Smallest fix, three parts:
- `K/transport.rs`: give the fence's status its own answer; a negative one is a fault, never "signalled". Read `revents`.
- **In an `Instead` turn and for CLEAR passes only** (in `Over` the marks would destroy Vulkan's finished picture, and nothing repairs it): before the kick, the CPU puts a mark into some pixels of every tile (map the dma-buf, SYNC start/end with WRITE). After the fence it looks for them. Any mark left: end the turn `Untouched` (the job is
  over, so Vulkan may go at once and draws the pass) and stop as `End::Over`. Every refusal between the marks and the kick (A2's new question too) ends the same way: in `Instead` Vulkan's clear covers them.
- LOAD passes cannot carry marks (they would be loaded). Compare the draws' area before and after; nothing changed at all means the same end. Or leave LOAD out of the first run.

Caution: that the CPU sees **our** writes through a 0x303 mapping was never measured (only Vulkan's, turn1, turn5 and turn6). If it does not see them, marks "survive" and Vulkan draws: safe, but it tells nothing. The opposite,
a mark overwritten by an old line of the GPU's cache, would hide a dropped render. So try marks once in a turn without a job: they must all still be there.

### A2. The last look at the clock comes before 15 ms of work, not before the kick
`P/uishared.rs:383` (`turn.wait` = `SharedTurn::holds`), then `:391` `job.submit`; `P/pvrexec.rs:1467-1513` and `:118-247`.

1. `holds()` says yes: at least a third of the limit (100 ms) is left.
2. `run_replay_to` then opens a connection, 16 heaps, about 45 buffers, imports, contexts and free lists, and only then kicks (`:247`). Median 13 to 17 ms (sess0 to sess3). With a busy CPU there is no bound; shadow113 was
   stopped by one.
3. If this passes the limit, iDroid lets Vulkan go. Vulkan restores and draws the pass and the passes after it.
4. We kick anyway. Our job writes this pass's picture over a **newer** picture. Vulkan owns the image then, so the write is also unordered.
5. Our "Drawn" comes too late: `End::Over`, Smelt stops. The picture stays wrong until iOS draws there again.

The test `the_guests_image_is_drawn_into_between_take_and_end` shows the order: "still ours", "import 30", "import 40", "kick".

Sure: the order is shown; that 100 ms go by there is suspected, and rare. Fix: give `Extra` a deadline or a closure and ask `holds()` once more right before `rctx.kick`; on no, free everything and end `Untouched`. The same
belongs before `ground.kick` in `Session::submit` (ui-sources), where a new slot may be made first.

### A3. What this run would do for the first time
PHONE-RUNS has turn1 (`=1`, end), turn3 (`=1`, never), and turn4, turn5, turn6 (`=1`, beside). So these never ran on the phone:
- `SMELT_SHARED_TURN=instead` in any form: `set_aside`, the four segments, `encode_turn_before`, the copy of the loaded target and its restore (`R/command.rs:875-1000`). rt's own test of it was compiled, not run.
- An import of one of iOS's AHardwareBuffers by a job of ours as the **target**, and any GPU write of ours through 0x303. In turn6 no texture was in place; in turn5 the "0" says the same. The screen's own buffer uses 0x3.
- Vulkan reading what we wrote.

Run 6 of SHARED-TARGETS (`Over`) does not test the last point: our picture equals Vulkan's, so if our write never arrives, the screen is right all the same. And its fallback is the worse one: a job that breaks off
in `Over` leaves a mixture with nothing to repair it, while in `Instead` Vulkan's recorded pass repairs it. **So `Over` need not come first.**

Order proposed, each step only if the one before was clean:
1. `=instead SMELT_UI_TURN=end` (run 5): iDroid's half alone.
2. `=instead SMELT_UI_TURN=never`, MAX=3: after the limit Vulkan must restore and draw. This is the path every failure relies on.
3. A **dry** `Instead` (new, a few lines in `turn::into`): draw into iOS's image, look at it with the CPU, then end `Untouched`. Vulkan restores and draws the pass, so the screen is right whatever we did. This
   proves the import, the write, the look and the repair together. It writes into iOS's image, so it needs the user's own yes, as steps 4 and 5 do.
4. `Instead` for real, CLEAR passes only (leave `SMELT_UI_LOAD` unset), a handful (`SMELT_UI_MAX`). There is no switch for the size; small sizes first would be new code.
5. The same with `SMELT_UI_LOAD=1`.

### A4. The code named for the run draws nothing `Instead`
- **main:** `turn::wanted` wants every source in shared memory. turn4 refused 5,739 passes for this and drew none in a turn. Without an equal turn, `equal_in_place` stays empty and `into` is never chosen.
- **ui-sources with `sources-reims-vgpu.diff`:** comparing works (turn6). But the diff copies sources only `&& !instead`, while `uilive.rs:682` passes `copies()` = true for `Instead` too. So iDroid gives the turn, the worker
  asks again with `false` (`turn.rs:229`) and refuses it: `shared-copy`. Vulkan draws, nothing breaks, but each such turn uses up one of the shape's `SMELT_UI_EACH`. Soon the shape gets no turns at all.
- ui-sources also calls `LateBytes::kept` and `with_kept` (`uishared.rs:91`, `:728`), which are neither in iDroid's tree nor in that diff, only in `piece2`. **So branch and diff do not fit together**; the branch's head needs piece2.

Fix: name one pair (branch, diff) for the run. With the present diff ask `wanted(.., copies() && what != Use::Instead)`. With piece2, A5 comes first.

### A5. piece2: a stale copy that says it is fresh (only if piece2 goes into the library)
`piece2/.../R/texture.rs:7882`, `R/submit.rs:1108` and `:2928`, `R/watch.rs:133-147`.

1. A command buffer (commit number 5) holds a copy of texture T that is to be kept. Its group has not gone yet, for example because another turn is on.
2. iOS writes part of T with `replaceRegion:`. The upload gets number 6, so it goes *behind* number 5. But `image_changed` raises T's count **at once**.
3. The group of number 5 closes. `take_uploads(through = 5)` leaves upload 6 behind. `went` then stores the count as it is *now*, with the change already in it, for a copy that holds the old texels.
4. A later `Instead` turn reads the kept copy. Upload 6 goes ahead of it, but its change was counted long ago. Count and mark agree, so `stale` stays false.
5. Smelt draws with old texels, and Vulkan's pass is left out.

`private_overs.owe` takes the upload's `number` for this very reason (`submit.rs`, the line above); `watches.changed` and `image_changed` do not. The host's writes into announced memory (`private_changed`) have the same gap.

Tried to refute: if a flush takes upload 6 along in step 3, the copy is right. And iOS may not write texels that a command buffer in flight reads. But the copy is of the *whole* texture, and an atlas that gets new
glyphs in a free corner is allowed. That iOS does it through this path is suspected; the wrong mark is shown.

Smallest fix: keep the number of a watch's last change, and in `goes` mark a copy STALE if that number is above the batch's `through`.

---

## B. Small, better fixed before

### B1. What counts as proved
`P/uilive.rs:368` (shape), `:385` (`in_place`), `:1208`, `:1305`.
The key is: the functions' names, load action, number of attachments, size. It leaves out the pipeline itself (blend, write mask), the textures' formats, the samplers and the clear colour. Since `f3e16fc` other clear colours
than zero are taken, so a shape proved with clear 0 opens iOS's image for a colour whose place in the tile was never seen on the phone. Once open, no later picture of that shape is compared. And a DIFFERENT, by copies or in
a turn, removes nothing from `equal_shapes` or `equal_in_place`.
Fix: put `t.pipes` (sorted), the clear words and the texture formats into `in_place`; on DIFFERENT remove the shape from both sets and bar it for the process.

### B2. A hang in a turn cannot be looked into
`P/uilive.rs:1264-1318`: `in_turn` never calls `dump`; only the copies path (`last`) and `shared` do. own2 was cleared up by replaying its dump. Fix: `self.dump("last", ..)` before the kick, at least for the first jobs
into iOS's image. It costs a write to disk while Vulkan waits, so before `take` where possible, or for the first few only.

### B3. A wait without an end, if the limit's thread dies
`O/offload/turn.rs:687-720` (`keep_limit`), `:649-685` (`ended`).
The thread "smelt-turn" alone ends a turn that is dropped, silent or `Broken`. It prints with `eprintln!`, which **panics** when stderr cannot be written (a full disk, where our dumps also go). A panic ends the thread, but
`kept` stays true, so later turns are given without a keeper. The next one that ends `Broken` or is dropped then holds every queue of the device for good.
Tried to refute: `end` calls `go_on` before it prints, so the turn at hand still ends, and `Drawn`/`Untouched` do not need the thread. It needs two rare things. Fix: `catch_unwind` around the loop's body, or
`let _ = writeln!(std::io::stderr(), ..)`, and `turn_off` if the thread ends.

### B4. The log cannot be checked as it is
`O/offload/turn.rs:613-616` and `:667-675`. `given` is printed for the first 10 turns only. `over: ...` is printed for the first 10 and for endings that are neither `Drawn` nor `Untouched`. The comparing turns come first and use these up, so
a run without a fault may show no `over: Smelt(Drawn)` at all. The sums come at ending 1, at every 10th below 100, at every 100th, and at `STOP`, so the last `passes left out` is not the run's last number.
Fix: always print `given` and `over` for `Instead`, and the sums after each `Drawn`.

---

## C. Can wait

- **C1.** `P/uishared.rs:390`: `held.1 = Broken` is set before `submit`. Refusals that send nothing (`Overlap`, `Region`, the pass limit, on ui-sources a job over `JOB_MOST`) and a refused import still end Broken: Vulkan waits out the
  300 ms, and Smelt is off. Safe, too harsh. Fix: `Untouched` for whatever returns before the kick.
- **C2.** `P/pvrexec.rs:283-309`, `:1515`: `render` frees everything and closes the connection before the turn ends. A destroy call may be retried for up to 2 s (`K/lib.rs`, `call`). If one fails, a good picture is reported as an error.
  Then Broken, and Vulkan draws: right, but slow. Fix: end the turn right after the fence and the look.
- **C3.** `K/transport.rs:302`: `poll` returning EINTR poisons the device as if the job hung. Fix: try again with the time left.
- **C4.** `R/submit.rs`, `pass` and `flush`: uploads and readbacks the host waits for still go to the driver during a turn. They take *every* pending upload along and move an image from its home layout, while a lent image is in GENERAL and
  belongs to FOREIGN. For the target, iOS would have to break Metal's rules. For a source, a `getBytes` during the pass is allowed. Suspected and rare: only colour targets and IOSurfaces of three formats are shared at all, and
  they are linear. Fix: leave uploads that hold a lent image until the turn is over.
- **C5.** `O/offload.rs:691`: "the executor is busy" ends the turn, but `uilive`'s state stays `Given` for 2 s (`GIVEN_FOR`), so no pass gets a turn in that time.
- **C6.** ui-sources `uisession.rs:754`: `look` reads the slot's memory back inside `land`, before the turn ends. Use `SMELT_UI_LOOK=0`, or look after `done`.
- **C7.** ui-sources: an import of iOS's picture stays in a slot after the job (up to 48, 96 MiB), so memory iOS let go of is held longer. Numbers are never used twice, so no wrong picture comes of it.
- **C8.** `SMELT_SHARED_TURN_MS` may be as low as 20. A third of it is then far below our 50 ms hang limit. Keep 300, or refuse values under 200.

**Accepted, cannot be fixed here:** a job that outlives the limit writes beside Vulkan. At least 100 ms are left at `holds()`, setup takes about 15 ms, and the kernel ended real hangs after 55 to 70 ms. With A2 fixed this needs a
hang of a new kind.

---

## D. Switches and shadow mode

**Off by default: yes.** `SMELT_HYBRID`, `SMELT_UI`, `SMELT_SHARED_IMAGES`, `SMELT_SHARED_TURN`, `SMELT_UI_TURN` each need an exact value; without them no event is made and nothing is split. A write into iOS's image needs all five, feature
`turn`, and a turn; `uishared::into` refuses without one.

**"Shadow mode can never write into iOS's memory": no, in two ways.**
1. `into` *runs in shadow mode*; in replace mode there are no turns at all. AGENTS.md gives a standing yes for "our own GPU submits in shadow mode", which taken literally covers this run. SHARED-TARGETS.md asks for a yes of its own for
   runs 6 and 7. **Take the stricter one and ask the user**, and put the exception into AGENTS.md.
2. `beside` does not import the target, but maps iOS's *sources* for GPU read **and write** (0x303, as the vendor does). Only the job's words keep it from writing there, not the mapping. A read-only mapping was never captured,
   so by the decoding rule it is no fix for now.

---

## E. Sound, and why

- **One decision for each turn.** `TurnCell::end` changes the state under its lock once; whoever comes later changes nothing. `leave_out` comes before `go_on`, and rt reads the word in `stage`, which it reaches for the restore and the pass only
  after the wait ahead of them was met (`next_ready`, `turn_on`). So Vulkan never drops a pass after a late "Drawn", and never draws one we drew in time.
- **Dying before the take:** refusal, panic, dropped record, busy executor, `SMELT_UI_MAX`: the turn ends Untouched, Dropped or Failed, and Vulkan's pass goes, whole. Its draws are always recorded.
- **Dying after the take:** guards on every way out (`Ends`, `Held`), a panic included. After Broken the turn stays until the limit, then restore and Vulkan's pass.
- **A command buffer that is never committed:** we give up after 100 ms, Untouched. The limit only counts from when Vulkan came, so it does not matter here.
- **The hand-over goes at once:** `step` returns `Goes` for a segment with a signal before anything asks `turn_on`; the same path serves After and Instead. Only the pass's own segments wait.
- **No circle:** no turn while copies are awaited, another command buffer's turn is open, or a scratch draw runs; no compile is begun while Vulkan waits. Our thread holds no lock of `uilive`'s across a wait. The
  executor's own lock is held across the GPU's fence, but nobody else takes it.
- **What the done signal covers:** the device has one `VkQueue`, so it covers everything submitted before it. Sources written by earlier Vulkan work are finished and released.
- **Layouts and owners:** the release (home to GENERAL, to FOREIGN) and the acquire are the exact mirror of each other, each image once, and the copy and the restore lie on the right sides of them. Ran in turn1 for After.
- **Buffers** are read after Vulkan came, so after the commit. What earlier commands of the same command buffer wrote is there. A Private buffer is refused.
- **A buffer changed after the commit:** we read rt's own block (`offload_rec.rs:142`), the same bytes Vulkan's pass would read later. A later commit may bring that block up to date while the turn is on, but only with bytes iOS wrote into a buffer
  still in flight, which would hit Vulkan as well; the turn only makes the time longer. Suspected at most, can wait.
- **Loop:** a pass that samples its own target's memory, under any view, is refused.
- **Contents iOS does not care about (point 5):** `Over` and `Instead` refuse them (`turn-undefined`, `turn.rs:94`; the same on ui-sources). So the mark colour cannot get into iOS's image. The new comment in `uipass` ("set this false and
  `clear` to zeros") is not wired up; until it is, **this refusal must stay**. It costs passes, not correctness.
- **Lifetime after a hang:** `Fence::wait` poisons the device, so no drop frees anything of the GPU's. The connection, the regions and the record (with the texture and its descriptor) are leaked on purpose. `run_replay_to` answers `Hung` from then on.
- **`'static` by leaking (`Ground`, session):** taken down only in `Ground::close`, in `render`'s order and only for a free slot. Every error path forgets it instead. The target's import goes right after the fence.
- **Row and render size:** the size is rounded up to 8, but the image state keeps the exact one. 780x1740 in rows of 800 ran in turn5 and turn6 with a mapping of just the image's size.

---

## F. What the log of an `into` run must show

Needs B4 first. Then, required:
- `turn: on, after passes and in their stead, at most 300ms each`.
- For each pass drawn: `N: pass P given, Instead`, `submit N: turn: DRAWN into iOS's image, Instead`, **and** `pass P over: Smelt(Drawn)`.
- In the last sums: `X passes left out of Vulkan's work`, X = the number of DRAWN lines; `holes 0`; `held ... us most` well under 200,000.
- New lines to add: the fence's status, the marks left (0), the time left at the kick.

**Not proof:** `submit N: turn: pass ... into iOS's own image`. `count` prints it while the job is still being described, before the last check and before any kick.

**Stop at once**, and do not run again before the user answers: `STOP`, `HOLE`, `Limit(`, `Smelt(Broken)`, `off for the session`, `hang what=`, `DIFFERENT` for a shape that was drawn into iOS's image, a mark left, a wrong picture, a reboot, lost adb.
- In step 2 of A3 (`never`) one `Limit(true)` and one `STOP` are the *right* result, as in turn3.
- `Dropped` is harmless if a line `pass P not drawn: ...` belongs to it (refused before the take). Without one it is a stop sign.
- `Failed("the executor is busy")` and `Smelt(Untouched)` are harmless: Vulkan drew.

On the phone: screenshots while turns are given and after the last one. A pass nobody drew stays visible until iOS draws there again, so one good screenshot at the end is not enough.
