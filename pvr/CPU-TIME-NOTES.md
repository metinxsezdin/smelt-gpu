# Where the CPU's time goes for a Settings picture (2026-12-25, by reading; since then land5)

**What is measured and what estimated for 120 pictures a second, and which run settles what: one table for GPU and CPU, GPU-TIME-NOTES.md, section 0a.**

**P** measured on the phone, **M** on the Mac, **R** reckoned, **S** supposed. "A picture" is one frame shown. Sources: `$PVRSP/hybrid/shadow1/out/{fresh2,land3,land4,tri4dry,vtimes1}`, SHARED-TARGETS.md section 10 and "The shape that fits a frame" (branch `ui-sources`).
Scripts and the expectation (`CPU-EXPECT.txt`): `$PVRSP/hybrid/sources/gputime/`: cpucount.py, seconds.py, rowslive.py, counters.py, levers.py.

## 0. In short
1. **The largest user of the CPU is not our thread but gpu-host without it: 19 to 23 ms a picture** over all its threads [P, an upper value]. Our own thread took at most 1.9 to 3.8, in runs with one to three turns a second. I had expected half or more to be ours: wrong. What the 19 to 23 consist of is measured for 3 to 5 of them. In steady scrolling it is 16.0 (land5, one pair of readings).
2. **Since land5 the threads are measured (end of section 4): none of iOS's or iDroid's was over 3.8 ms a picture there.** landrows has two more pairs, and there the app's thread is at 5.1. Before them there was only a bound: 109 to 116 pictures in the best seconds, so no thread that works once a picture needed more than 8.6 to 9.2 ms there.
3. **If every pass were ours, as built today: some 60 ms a picture of our thread** (47 if the GPU stays awake) [R]. No single change brings it under 8.3. One turn a row takes most away; kept jobs and buffers in place are worth much only together.
4. **A picture has 3.2 rows, not 1.9** [P]. iOS sends one command buffer a picture and iDroid makes several of it. For our thread that is 1.2 to 2.4 ms a picture, for the GPU some 0.6.
5. **Does a picture fit into 8.3 ms? On paper, narrowly, with all five changes: two threads of ours beside iOS's and iDroid's. The longest we know is ours with the kept passes, the asking and the kicks: 6.3 ms with one row a picture, 7.5 to 8.7 with today's 3.2.** The second has 2.2 to 3.7. On one thread 8.6 to 11: no, unless the thread stays warm (6.7 to 7.6) [S].

## 1. What a picture costs today, by process [P]
TIME+ of `top` at two moments 78 to 82 s apart, over the pictures shown between (the logs' ten-second windows, laid on the clock by stamped lines to within 0.7 s). All threads of a process together, at whatever clock the cores had.

| ms a picture | fresh2 (2,940 pictures) | land3 (4,017) | land4 (3,815) |
|---|---|---|---|
| gpu-host, all | 26.4 | 21.1 | 21.6 |
| of it our thread `smelt-ui`, elapsed, so at most | 3.8 | 1.9 | 2.3 |
| **gpu-host without it** | **22.7** | **19.2** | **19.4** |
| backboardd (draws iOS's pictures) | 9.5 | 7.1 | 7.6 |
| the app, Settings, its start included | 9.5 | 5.9 | 6.3 |
| SpringBoard | 3.3 | 2.0 | 2.3 |
| all of iOS | 25.7 | 17.6 | 18.5 |
| Android: the GPU's kernel thread, surfaceflinger, system_server, the display, the panel app | 18.3 | 12.5 | over 8.4 (the first not listed) |

- **Upper values.** Between the two moments lie the app's start, some 2 to 3 s of compiling, and long stretches at 6 to 50 pictures a second. backboardd used the same 28 s in all three runs, for 2,940 or 4,017 pictures: the price a picture depends on clock and pace.
- "The app" is told by its start between the two looks, not by its name.
- **The percentages of `top` say nothing here.** `ui.sh` runs `top` and only then swipes, so every sample shows a screen that stands still; `top-threads.txt` is empty in land4 and idle in the others. The next run would repeat that.
- *All together some 51 ms a picture in land3.* At that price 120 pictures would keep six of the eight cores busy. The best seconds show that more is possible than this price says.

**What is known of gpu-host's part** [P, elapsed, so at most], ms a picture: commits 0.8, of which 0.6 bring iDroid's copies of iOS's memory up to date; our hook's recording 0.3 and plan 0.1 to 0.25; iOS's calls 0.2; cache flushes and invalidates 0.3 to 1.2; from a commit to its submission 1.2 to 1.5, waiting included; the window's copy 1.4 to 1.9.
**Some 14 ms and more have no name.** What must be in there: iDroid's walk through iOS's commands and Vulkan's recording of 24 passes and 176 draws, the vendor's driver, its threads.

**Drawing a pass ourselves does not take Vulkan's recording away** (by reading `set_aside`, `encode_turn_before`). iDroid records every pass and asks for the turn after its encoder has ended; "drawn" leaves out the submit alone. That is right as long as Vulkan must be able to step in. How much it costs is not known.

**The seconds of Settings** [P]: five runs agree. A picture has 24 to 25.5 passes, 175 to 178 draws and one command buffer of iOS's. At 95 pictures a second and more: swap to picture 12.8 to 13.7 ms, GPU 6.9 to 7.1.

## 2. The rows, live
| a picture [P] | fresh2 | land3 | land4 |
|---|---|---|---|
| passes, the present alone taken off | 24.4 | 24.4 | 24.3 |
| **rows, the present alone taken off** | **3.10** | **3.31** | **3.35** |
| ended by an event | 1.0 | 1.0 | 1.0 |

land5 has 3.09 rows and 24.2 passes. The recording had one row a command buffer, and section 10 reckoned with 1.9 a picture. *Inferred, not seen:* the rest are iDroid's own cuts, always at an encoder's end. It has two rules (`decode/split.rs`, `cmdbuf.rs`): a buffer of 16 KiB and 8 encoders or more is dealt to two threads in parts (Settings' has 35 KiB and 25 encoders), and one that is walked for 250 us is committed so far. **landrows names it (2026-12-25): by time 2.12 a picture, by the deal 0.00;** 1.00 ended by an event, 1.00 by the command buffer's end, which is the present. So without the cut by time a picture would be one row. I had taken the deal for the likelier: wrong.
**So iDroid should not cut where the passes are to be one row of ours.** What Vulkan loses by that (the GPU starts later) is to be looked at. 0.44 of the cuts a picture lie inside a chain; the others fall between passes that no rule for chains keeps together (`cutslive.py`).

## 3. Our thread if every pass were ours [R]
Prices: section 10 (medians of the phone by draws, mostly on a cold thread), for 24.4 passes, 1.3 of them large. Kept: the Mac's shares. In brackets: the thread with the kept passes, the asking and the kicks + what is made anew.

| ms a picture | the GPU asleep before every turn | awake after the first | and the thread warm [S] |
|---|---|---|---|
| **as built: every pass a turn, made anew** | **60** | 47 | 27 |
| FAST alone | 54 | 41 | 24 |
| kept jobs alone | 48 | 35 | 23 |
| buffers in place alone | 46 | 33 | 21 |
| **one turn a row alone**, 3.2 rows | **37** | 35 | 18 |
| making at the commit alone | 60 | 47 | 27 |
| all but buffers in place, one row | 21 | 21 | 12 |
| all, 3.2 rows | 11.0 (8.7 + 2.2) | 9.8 (7.5 + 2.2) | 7.6 (6.5 + 1.1) |
| **all, one row** | **8.6 (6.3 + 2.2)** | | **6.7 (5.6 + 1.1)** |
| all, 3.2 rows, no large pass ever kept | 12.2 (8.4 + 3.7) | 11.0 (7.2 + 3.7) | 8.1 (6.4 + 1.8) |

**Making at the commit takes no work away.** It shortens what Vulkan waits: section 10 has 4.6 to 2.6 ms for a median row, 1.1 to 1.2 expected for a single cold turn. It matters for the picture's age, not for these sums.
**Left out:** the look after the job and the end of a turn (1.3 ms a turn, cold), copies of what a row loads, the wait for a slot, two threads slowing each other down.

**Too low as it stands, by a7648c1598bf253e4's reading (2026-12-25):**
- *A kept pass is cheap only in the slot that had it last.* Today the first free slot that fits is taken, so in a row the jobs move on and everything that differs is written: `write` is 128 to 131 us (land3, land4) or 448 (fresh2) at the median, against the 36 to 76 reckoned with. For 23 passes that is **2 to 9 ms more, so "all, one row" is 11 to 18 until a slot is chosen by its last job.** That choice is in main since 77da70d, for kept jobs alone (`SMELT_UI_KEEP=1`), and has not run on the phone yet.
- *The counting and the log's line of every job* (`counted`) are not in the table: 68 to 99 us at the median, 149 to 271 at 90 %, so 1.7 to 2.4 ms a picture if every pass had one.
- *A new slot* costs 7 to 10 ms and comes with new programs: nothing in steady scrolling, a stutter where something new appears.
- `target` and `invalidate` (1.2 to 1.6 and 0.3 to 0.5 ms) belong to the test. They are not in the 60 either.

| lever | what of it is measured | what is not |
|---|---|---|
| kept jobs | M: 21 to 24 % of making and checking, 202 jobs right. R: 95 % of Settings' passes by the recording's calls | the phone; the share live (80 % over the whole recording, if size and format count) |
| FAST | M: 40 % off. P: 612 pictures right | the gain on the phone: joint4 ran hot and says nothing |
| buffers in place | P, iOS off: the GPU reads right, a clean takes 8 to 48 us, a copy 22 to 166 for the same bytes; today's lap 377 (fresh1) | the 250 us less in making and writing; anything with iOS on |
| making at the commit | P: Vulkan comes 1.96 ms after the signal's request at the median (step3k) | everything else |
| one turn a row | P: asking, waiting and first kick 1.1 ms; later kicks 35 us; GPU 0.47 (`row`) | a row beside iOS |
| warm thread | P: making and checking 0.47 of cold, passes 11 ms apart against 99 | that it holds for the other steps |

**No blocker in the code any more** (775b949): iDroid says of each buffer whether a shared picture lies in its pages (`over_a_surface`), and with the feature `commit` buffers in place and `SMELT_UI_EARLY` can take a pass. How many passes they really take only `cpu2` shows; its bar has that count. Before it `hostbuf2` has to show that the GPU reads iOS's kind of memory through a mapping it cannot write.
Without buffers in place the end is 21 ms, not 8.6 [R].

## 4. What follows
**The order for the CPU:**
1. Measure the threads (below): done, land5 and landrows: ours first or the app's beside it.
2. One turn a row, and iDroid not cutting inside one. The largest step, on the CPU and on the GPU.
3. Kept jobs (`cpu1`), then buffers in place and the making at the commit with them (`hostbuf2`, `cpu2`; bars frozen, `$PVRSP/hybrid/sources/cpu12/BAR.txt`).
4. FAST, turned about within a run (`SMELT_UI_FAST=2`): it is there; no planned run has it.
5. The making at the commit, then the second thread, if the warm figures do not hold.
6. Vulkan's recording for passes that are surely ours: only if step 1 shows that it is large.

**What the first run must measure** (as written before land5; the first point is done, but for its second opinion):
(Written: `$PVRSP/hybrid/shadow1/tools/run/threads.sh` and `threads.py`, tried on made-up text alone; the expectation and the bar in `threads.BAR.txt`, frozen before any reading.)
- **CPU by thread while Settings scrolls:** two readings, some 20 s apart, of `comm` and `schedstat` (time on a core, time waiting for one) of every `/proc/PID/task/*`, for gpu-host, backboardd, the app and SpringBoard, **with swipes going on between them**, and the pictures between the two from the log. The app's own user can read them. Any iOS run can carry it. (iDroid has such a count too, `pacing::write_at_ask`, but nobody calls it on the phone, and it puts our threads and `gpu-client` under "rest".)
- **The same without Smelt's hook,** or the hook's part stays hidden in iDroid's.
- **For our thread:** `cpu-us` and `core` in every turn's line; land3's and land4's turns beside Vulkan have neither.
- **The cores' clock** over the same span, if the phone lets us read it. Without it two runs cannot be compared.
- **Who cuts the rows:** iDroid's reason for each cut, one word in the `rows` line. This one does need a library.

*What would change the plan:* one thread of iDroid's or iOS's over 8 ms at 100 pictures a second. Then that thread is next, not ours.

### Measured by thread: land5 (2026-12-25) [P]
Settings scrolling, 20.5 s, 1,933 pictures, 94 a second: **one pair of readings.** The other had 39 a second and does not count, so the bar's second opinion is missing.

| ms of CPU a picture | | waits for a core |
|---|---|---|
| the app's main thread | **3.79** | 0.64 |
| `rvg-lane`, the busiest; the three together | 3.15; 6.69 | 0.57 |
| backboardd's busiest thread; the process | 3.11; 6.2 | 0.82 |
| `m2v-submit` (two thirds of it in the kernel) | 2.76 | 0.25 |
| `m2v-complete` | 1.73 | 0.30 |
| Smelt's threads together, in shadow | 0.78 | |
| gpu-host as a whole; everything of the app's user | 16.0; 30.1 | |

**By the frozen bar (under 5.0): ours first.** No thread of iOS's or iDroid's stands in the way of 120 at this price; our own, reckoned at 6.3 and more, does. gpu-host's 16 ms are spread over many threads, which is why the large sum was no obstacle.
**The second opinion, landrows** (the same bar, two valid pairs, 87 and 85 pictures a second): the app's thread 5.11 and 5.16, `rvg-lane` 2.93 and 3.74 (8.1 and 8.0 the three together), backboardd 3.47 and 3.55, `m2v-submit` 3.35 and 3.23, `m2v-complete` 2.33 and 2.09, gpu-host 19.5 and 18.9, ours 0.8.
**By the bar that is "beside ours", where land5 said "ours first".** Within landrows the two pairs differ by a hundredth, between the runs the app's thread differs by a third, at like clocks of the cores (2.2 GHz on the middle ones in both). Why is not known. The higher one is to be reckoned with.
*Expected:* backboardd as the longest, 4 to 6: **wrong**, it is the app, and lower. The window's thread 1 to 2: wrong, 0.47. Right: the lane, `m2v-submit`, `m2v-complete`, gpu-host as a whole (13 to 18), SpringBoard under 1, the waits, ours.

### The run for the whole picture: `picture1` (written 2026-12-25, not run)
What a picture's passes really cost our thread and the GPU, beside iOS: `platform/src/uilive/picture.rs` (feature `timing`, `SMELT_UI_PICTURE=1`, off), bar, reader and script in `$PVRSP/hybrid/picture`.
- *No turn.* A turn for a whole picture would hold Vulkan for 5 to 16 ms [R], over the limit of 5 agreed with the user for shadow mode. So the passes of one real picture are first drawn by copies, as ever, and then go behind each other into memory of our own: for the GPU's time while Settings stands still
  and Vulkan has nothing to do, for our thread's time also while it moves.
- *Three ways:* all in one row; the same in three, as iDroid's cut by time leaves them; and each job made, laid and kicked before the next one, which also says how long a turn would have held Vulkan.
- *What stays open even then:* a turn's own price, the hand-over between the drivers, jobs that read what the job before drew.

## 5. Expected and come out
| written before | came out |
|---|---|
| 3,500 to 5,000 pictures between the looks | 2,940, 4,017, 3,815: one below |
| backboardd 5 to 8, the app 5 to 8, SpringBoard under 2.5 | 7.1 to 9.5, 5.9 to 9.5, 2.0 to 3.3: fresh2 over all three |
| all of iOS 12 to 20 | 17.6 to 25.7 |
| gpu-host 16 to 24, half or more of it our test | 21 to 26, **9 to 14 % ours: wrong** |
| gpu-host without us over 12 would change the plan | **19 to 23: it does** |
| the runs agree within 25 % on iOS's part | no, 34 % for backboardd |
| the longest thread ours, 6.7 | 6.3 to 8.7, among those known |

Seen before the expectation was written: the raw TIME+ values and section 10's table. `levers.py` adds up known prices, no expectation was written for it.
**Not checked:** why the app's thread was a third dearer in landrows; what a thread does inside its time; whether the mix of passes by draws is the recording's (74 % have one draw), though draws and passes a picture agree with it; what a home picture costs.
