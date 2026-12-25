# Where the GPU's time goes: our passes against the vendor's (2026-12-24, brought up to date 2026-12-25)

By reading logs and source alone: no phone, no build, no test run. Scripts: `$PVRSP/hybrid/sources/gputime/`. Runs: joint1, joint3c, kinds1, joint4, step3j, step3k, step4d, vtimes1, vkw3, fence2, and those that ran while this was being written: `sizes`, vkrows, vkrows2, `plug`.
**[M]** measured, **[I]** inferred from measurements or source, **[S]** supposed. Times in us unless said otherwise; "3D" is the kernel's 3D end less its TA end; "front" is the TA's end less the kick's return.

## 0. In short

1. **The 554 and the 292 do not measure the same thing.** 554 is one job alone, from the kick's return to our waking. For step4d's turns (16 draws) that is some 460 of front, **62 of 3D** and 25 of waking [M]. 292 is the vendor's busy time over passes of
   which four in five are tiny.
2. **The same pass, alone, at the same clock, costs him what it costs us** [M]: home's pass 542 against our 590, the display's pass 917 against our 854 (section 2). There is no gap of 1.9 in the drawing.
3. **His 292 is mostly a fixed price for each pass, not drawing.** A pass of 1 tile and one of 130 tiles cost him the same 220 to 240, at 396 MHz nearly as at 1,094 [M]. The small passes have 5 % of the tiles and take 63 % of his time.
4. **Our small pass is not dearer than his. That claim is withdrawn** [M, `plug`]. Behind a long job an 8x9 pass of ours costs **58** (43 to 68), his 81, both with three colours at 396 MHz; at the very worst reading of late stamps ours is 108, still short of "dearer" (section 6). The 176 of `sizes` was the price of a row that begins on an idle GPU.
5. **What costs is the gap, not the pass** [M for 8x9]. The same job costs 58 in a busy queue, 200 to 250 in a row from an idle GPU, and 360 to 570 alone (three rows, one of them not counted), from its call's return to its end. **A row of passes has to be kicked together** (section 7).
6. **A row of eleven passes kicked together takes 0.47 of the time it takes one by one** [M, `row`]: 355 against 749 a pass. The bar was one half: one turn for a whole row is worth building.
   **A Settings frame of ours, with that row's prices: 7.1 to 7.9 ms at 396 MHz, 4.8 to 6.6 at iOS's mean clock of 587, against his 7.1 there** [I] (section 7). That is for two rows a picture; live there are 3.2, which adds some 0.6 at 396 MHz. The 2.2 to 6.5 that stood here were too low: its large passes were taken from a faster clock.
7. The change of address space and iOS's three colours cost nothing; iDroid's barrier costs him 52 a pass [M, vkrows, vkrows2].
8. The small levels of the blur chains as compute would save some 0.4 ms a frame at most, and a kernel's write rounds otherwise than a pass does (section 8): closed.

**Expected before it was counted.** The first tables were looked at without an expectation written down: that rule was broken. For the matched pairs and the budget one was written first (`EXPECT.txt`), when the single medians had been seen:

| | expected | came out |
|---|---|---|
| home's pass, ours over his | 0.9 to 1.2 | 1.09 |
| the display's pass | 0.8 to 1.1 | 0.93 |
| Settings' pass of some 135 draws, both on a busy phone | 0.8 to 1.3 | 1.02 as logged, 1.28 with his timestamps' cost taken off |
| a Settings frame of ours in a row, without the display's pass | 3 to 5 ms | 1.5 to 5.2 with small passes at 30 to 130, as `sizes` expected; 4.7 to 7.6 with what `sizes` then measured. For the 58 of `plug` I expected 2.5 to 5.4; it came to **2.2 to 5.5** |
| small passes | under 5 % of the tiles, over half of his time | 4.9 %, 63 % |

## 0a. The goal: 120 pictures a second (state 2026-12-25, through cpu1)

120 pictures a second leave **8.3 ms** for each. The GPU has to get through a picture's work in that time, and so has each single thread; the CPU's threads run beside each other, so their sum need not fit. All of it is for Settings while it scrolls.
"Measured" is on the phone unless it says Mac. "Estimated" is a sum or a share laid on measured prices. The runs named as settling a line are planned; none of them has run.

**The GPU**

| | what | value | measured or estimated, from | the run that settles it |
|---|---|---|---|---|
| G1 | the vendor's work for a picture, at 95 pictures a second and more (a sum that counts overlaps twice; the display's pass, some 0.45, is not in it) | 6.5 to 7.1 ms | measured: fresh2, land3, land4, land5, land68, tri4dry, vtimes1 | settled |
| G2 | most pictures iOS showed in one second with him | 109 to 119 | measured: the same seven runs | settled |
| G3 | a pass of ours, eleven kicked together | 355 us; the row 3.9 ms | measured: `row` (396 MHz, iOS off) | settled for that row |
| G4 | the same, each waited for | 749 us; the row 8.1 ms | measured: `row` | settled |
| G5 | what one gap costs | some 424 us | estimated from `row`'s stamps | none needed |
| G6 | an 8x9 pass of ours behind a busy GPU | 58 us | measured: `plug`. **108 at the worst reading of late stamps: estimated** | none planned. We are shown neither dearer nor cheaper than G7 |
| G7 | the vendor's, the same | 81 us | measured: vkrows2 | settled |
| G8 | rows a picture is cut into, the present apart | 3.1 to 3.35 | measured: fresh2, land3, land4, land5, landrows. **iDroid's cut by time makes them: 2.12 a picture, its deal to two threads 0.00: measured, landrows.** Without the cut a picture would be one row | settled |
| **G9** | **our whole picture, 24.5 passes, 3.2 rows, the display's pass (0.45) not in it** | **7.7 to 8.5 ms at 396 MHz; 5.2 to 7.1 at 587** | **estimated from `row`'s prices; the clock is the runs' mean (577 to 600, measured: fresh2, land3, land4, land5, tri4dry)** | `picture1`: all passes of one real picture, in memory of our own, beside iOS, without a turn (`$PVRSP/hybrid/picture/BAR.txt`). Without a turn's own price and the hand-over |
| G10 | the same with one row a picture | 6.6 to 7.4 ms at 396; 4.4 to 6.2 at 587 | estimated as G9 | `picture1`: it times one row and three |
| G11 | a landing with rows of its own instead of full ones | 657 us full; 380 | measured at 396 MHz: land5 (22 landings), landrows (**4 landings, its bar asks for 10**, so it is not judged). Expected were some 200 less, from `sizes` | not settled; any further run with `SMELT_LANDING_ROWS=own` adds to it |
| G12 | what the fence on the 3D alone could save | 0.4 to 0.7 ms a row at most | estimated from `row` | `row3d` part A, frozen, held back: only if G9 comes out too long |

**The CPU.** The figures by thread rest on **three valid pairs of readings in two runs**: one in land5 (94 pictures a second), two in landrows (87 and 85). The two runs differ by up to a third.

| | what | ms a picture | measured or estimated, from | the run that settles it |
|---|---|---|---|---|
| C1 | the longest thread not ours: the Settings app's | 3.79; 5.11 and 5.16 | measured: land5; landrows | settled for shadow mode. By the frozen bar landrows says "beside ours", land5 said "ours first" |
| C2 | iDroid's busiest: `rvg-lane`; `m2v-submit` | 3.15, 2.93, 3.74; 2.76, 3.35, 3.23 | measured: land5; landrows | as C1 |
| C3 | backboardd's busiest | 3.11; 3.47 and 3.55 | measured: land5; landrows | as C1 |
| C4 | gpu-host as a whole; all of the app's user | 16.0, 19.5, 18.9; 30.1, 34.9, 35.5 | measured: land5; landrows | as C1 |
| C5 | Smelt's threads in shadow | 0.78, 0.81, 0.83 | measured: land5; landrows. It says nothing of C6 | - |
| **C6** | **our thread if every pass were ours, as built** | **47 to 60** | **estimated: prices of joint1, joint3c, step3k and fresh1 (measured) times the passes of a picture** | none: no use in running it |
| **C7** | **our longest thread with all five changes** | **6.3 with one row, 7.5 to 8.7 with 3.2; the second thread 2.2 to 3.7** | **estimated** | `picture1`, but for a turn's own price (some 0.55 a row, estimated). `cpu1b` and `cpu2` settle C9 to C11, the parts of it. **It rests on kept jobs, which are not right on the phone yet** |
| C8 | on top of C7 while a kept job goes to any free slot | 2 to 9 | estimated: `write` 128 to 448 us, measured in land3, land4, fresh2, times 23 passes | the choice is in main since 77da70d, for kept jobs alone: `cpu1b`, `picture1` |
| C9 | a kept job against one made anew | 0.21 to 0.24 of the time | measured **on the Mac**. **On the phone 0.25 (0.2 to 0.4) estimated.** cpu1 ran and was WRONG: one word of a kept job was another than in the job made anew (caught before it was sent), so none of its times counts | its repeat, `cpu1b` |
| C10 | buffers in place, saved for each job | 0.25 to 0.4 | estimated | `cpu2`, only after a run of kept jobs that is not wrong (`hostbuf2` was right) |
| C11 | made at the commit: Vulkan's wait, 1.5 at the median, shorter by | 0.4 to 0.9 a turn | estimated, the 1.5 too (from fresh2's log). It saves waiting, no CPU time | `cpu2` |
| C12 | FAST: making and checking shorter by | 40 % | measured **on the Mac**; on the phone joint4 said nothing | none planned: it is left out of `cpu1` and `cpu2` |
| C13 | a thread that stays warm: making and checking | 0.47 of a cold one | measured: step3j against step4d, two runs. **That C7 falls to 5.6 to 6.5 with it: estimated** | none planned |
| C14 | Vulkan's recording of passes that we draw | not known | neither | none planned. A run without Smelt's hook gives a base for it, not the figure |

**Read from it**
1. **Whether 120 can be held is not measured anywhere, for neither side.** The two lines that decide, G9 and C7, are both estimates. `picture1` is made to settle them for our own part.
2. **By these estimates both lie at the edge with today's 3.2 rows** (the GPU over it at 396 MHz once the display's pass is added, inside at 587) **and inside it with one.** So iDroid's cut by time weighs on both sides. 0.44 of its 2.12 cuts a picture lie inside a chain (landrows):
   a diff that keeps chains whole (`landing/diff-keep`) leaves a picture near three rows.
3. **No thread of iOS's or iDroid's is in the way of 120 at these prices, but the app's own has little to spare:** 5.1 of 8.3 ms in landrows, 5.9 with its waiting for a core.
4. **Still without a run:** a turn's own price for a whole row, the hand-over between the drivers, and jobs that read what the job before drew. A turn for a whole picture would hold Vulkan for some 5 to 16 ms [estimated], over the limit of 5 that the user set for shadow mode; `picture1` measures how long, without holding anybody.

## 1. The vendor's price

**What is in the figures.**
- *iDroid's line a second* (7.11 ms a frame): the sum over iOS's command buffers of end less start, each from top of pipe to bottom of pipe [source]. A sum, not a union: two that overlap count twice, so it is an upper bound. The display's own pass is **not** in it [I: in quiet seconds the line has one pass of 16 to 18 draws a command buffer]; it adds 443 at the median (10 to 90 %: 282 to 727).
- *vtimes1's time a pass*: bottom to bottom. What lies between two passes is in neither: 67 a pass in the busy seconds.
- *The timestamps themselves cost.* In 78 busy seconds the sampled command buffers took **1.25 times** as long a pass as all of that second did (10 to 90 %: 1.09 to 1.41). So every time a pass from that log is too high by about a quarter.

**A price that adds up**, from the 1,282 sampled command buffers of the busy seconds. Each pass gets its own time and 67 for what lies between; all is scaled by 0.76 so that the sum is the 7.11 ms. Supposed: that the timestamps' cost falls evenly. If all of it fell on the small passes, they would still have 3.7 ms, half of the sum.

| target | passes a frame | as logged, mean / median | price a pass | ms a frame |
|---|---|---|---|---|
| 1 to 4 tiles of 32x32 | 10.6 | 247 / 222 | 240 | 2.5 |
| 5 to 40 | 4.7 | 246 / 223 | 239 | 1.1 |
| 41 to 130 | 3.8 | 216 / 199 | 216 | 0.8 |
| full size | 5.4 | 567 / 415 | 484 (from about 100 to over 1,000) | 2.6 |
| **sum** | **24.5** | | | **7.1** |

**How much is waiting?**
- *For the command buffer before:* little. With one pass in a command buffer the whole is 70 longer than the pass (40 to 135).
- *Of one pass for the one before it:* nearly all of a small pass's price [I]. It does not grow with the tiles; from 396 MHz to 800 and more the small clearing levels go from 303 to 235, the full-size passes from 703 to 441. 12 % of the smallest passes show under 60, down to some 15: about what the drawing takes when nothing is waited for.
- *A likely cause, from metal2vulkan's source* [I, not tried]: a barrier from all commands to all commands around every pass, so that its vertices wait for the last pass's pixels. The other candidate is a fixed price of the firmware's for each kick.
- *Not the cause:* 4,563 of 12,965 passes, the later levels of the chains, were interrupted once, that is ended and begun again. They cost the same as those that were not (261 against 272 up to 4,096 pixels, 306 against 259 up to 32,768).

**A price by draws cannot be made from this log.** Its passes have no number of draws and no function names. Fits over the seconds and over the command buffers gave negative prices, for the counts rise and fall together. **What would do it:** the number of draws and the pixel functions in the label, and a mode that writes
the label and the whole command buffer's time *without* the stamps between passes (`pass_trace.rs`, `render` and `end`): thousands of command buffers, no added cost, and then a fit.

## 2. Ours

Kernel times. "Alone": in a turn (Vulkan held), or in a second in which iOS used under 150 ms of the GPU. The jobs beside iOS wait for its work too, so their 3D is an upper bound.

| pass | jobs | front | 3D, median (10 to 90 %) |
|---|---|---|---|
| 16 draws, loads, changes some 210 pixels (turns) | 542 | 466 | **60** (34 to 152) |
| 12 draws, the same way | 336 | 434 | 64 (43 to 221) |
| 32 to 37 draws, two or more functions with glass | 166 | 440 | 476 to 578 |
| 7 draws, 1.26 million pixels changed | 144 | 468 | 1,262 (1,171 to 1,369) |
| 79 draws, 0.97 million, 396 MHz | 5 | 594 | 2,732 |
| the display's pass, 1 draw over all | 67 | 339 | 477 (377 to 609) |
| small, **clears**, drawn into a full-size target (joint3c, busy) | 249 | 300 | 501 (217 to 1,220) |
| small, **loads**, drawn into a full-size target (kinds1) | 23 quiet, 113 busy | 350 | 87 and 140; the lowest quarter 53 and 37 |

- **The front is 300 to 510 whatever the pass,** 1 draw or 135, 396 MHz or more: the way through the kernel, the firmware and the TA, not work.
- **The 3D goes by the pixels drawn and stored.** Loaded tiles that nobody touches cost next to nothing. Pixels *changed* are only a hint of it: a pass of 3 draws in step4e changed 13,000 and took 1,340, so it must have shaded far more.
- **In a row the front is hidden** (vkw3, 396 MHz, a loading composite): the TAs of four jobs ended within 6 to 16 of each other while the first 3D ran; 3Ds ended 426 to 563 apart, but for one distance of 1,136 while Vulkan's copies ran. The fifth or sixth TA ended only once the first 3D was over, so some four run ahead.

**The same pass, both drivers:**

| | the vendor | ours |
|---|---|---|
| home, 16 to 18 draws, 396 MHz | **542** (525 to 545; 81 passes in 7 s of vtimes1, by the line a second) | **590** to the 3D's end (414 to 750; 100 jobs), of it 3D 69. In turns some 530, clock not logged |
| the display's pass, 396 MHz, alone | **917** (871 to 1,032; 21; with timestamps) | **854** (736 to 1,322; 86), of it 3D 524 |
| Settings, 130 to 139 draws, busy phone | 905 (633 to 1,531; 148; with timestamps), 724 if they cost 1.25 | 3D 926 (460 to 1,517; 85, beside his own work) |

**Why his figure is vtimes1's alone:** those are seconds without a submit of ours. In joint1, joint3c, kinds1 and joint4 every such second but one had 2 to 6 shadow jobs of ours, and there his pass took 636 to 1,345, mostly around 1,000; the one second without took 609. So our jobs and his hold each other up, and
ours, from those same seconds, are if anything too high.

His begins at the top of the pipe, ours at the kick's return, so they differ by what lies between those two. The third pair is matched by place in the row and size, not by name: his log has no names. In the recording run1 that pass has 135 draws.

**In a row from an idle GPU, `sizes`** (iOS off, 396 MHz throughout, six jobs a row, each in an address space of its own, four counted rows an arm). A row's sum over its five distances is used, for two fences often end together and single distances run from 3 to 515:

| | mean a job | the four rows |
|---|---|---|
| 8x9 in a target of 780x1740 | 392 | 377 to 420 |
| 8x9 in a target of 8x9 | **176** | 152 to 226 |
| 224x112 in its own | 315 | 291 to 342 |

- *These hold for a row that begins on an idle GPU* (section 6). Its long jobs keep the queue busy by themselves, its short ones do not. So the 392 may stand for a busy queue as well, the 176 does not, and a cut target may save up to 330 there, not 216 [I].
- 1,374 more tiles cost 216: **0.16 a tile.** So 224x112's 28 tiles are 4 of its 139 more, and the rest is its 25,088 blurred pixels, some 5.4 for each thousand.
- **Correction:** the 43 to 90 of 3D that a cheap job shows alone is not its price in a row. What lies between two jobs hides in the front when a job is alone. The same holds for hostbuf's 43: it is one address space, but no row.

**Waiting for the pass before by a fence** (fence2, one run of six jobs each way): the row's sum is 599 a job with the fence and 628 without, or 477 without its last distance of 1,233. So it costs **between nothing and 120 a pass**; one run does not say more.

**The frame, in a queue that never runs dry, as reckoned BEFORE `row` ran; section 7 has the measured one.** Per frame of Settings:

| | passes | each | ms |
|---|---|---|---|
| up to 4 tiles | 10.6 | 58 | 0.6 |
| 5 to 40 tiles, 81,000 pixels together | 4.7 | 58, and 0.5 to 5.4 for a thousand pixels | 0.3 to 0.7 |
| 41 to 130 tiles, 223,000 pixels | 3.8 | the same | 0.3 to 1.4 |
| full size | 5.4 | cheap ones 60, the others by kind: alone or the best tenth (low), beside iOS (high) | 1.0 to 2.7 |
| **together** | **24.5** | | **2.2 to 5.5** (4.7 to 7.6 before) |

*Measured:* 58 for 8x9 alone. If that is 108 (section 6), a frame has 1.0 more: 3.2 to 6.5. *Supposed:* that every small pass has that floor; the price of its pixels (0.5 is his nine taps, 5.4 iOS's own program in `sizes`, from an idle GPU); that nothing waits. A pass that samples the one before it has to wait for it: 0 to 120 each (fence2), up to 2.3 ms a frame. The display's pass comes on top, some 0.45, for both.
**Not claimed: that we are cheaper than he is.** His rows run from 68 to 137, went through Vulkan's submits, and were taken half an hour earlier; the bar had no line for it. Nor is 7.1 his price for an unhurried queue: it holds iDroid's barriers.

## 3. What our job does that his does not

`uiwhole.rs` gives a reason for each word of ours that differs from a captured job of the same pass (34 in the commands, 22 in the stream, for one draw). Read for cost, not run again:

| | his | ours | cost |
|---|---|---|---|
| kicks | one for each render | the same | none |
| TA and 3D of neighbours | may overlap; his small passes look as if they do not | waited for one by one today; overlapping in vkw3 | **the front, some 460** |
| target | as large as the pass | in shadow runs always 780x1740, and a clear fills all of it | **216 for a small clearing pass** from an idle GPU (`sizes`), up to 330 in a busy queue [I] |
| compression (FBC) | off for iOS's targets, for they have the feedback loop's usage (UICAP-NOTES 7) | off | no difference |
| layout | twiddled; in rows where the image is shared | rows | none seen: his frame took 6.81 ms with shared images in rows (step3k), 6.85, 6.73 and 7.11 without (joint1, joint3c, vtimes1) |
| size of the render | rounded up to 8: 784x1744 | exact | none to speak of |
| partial render, its buffer, its program | there, not used | not there | none unless one happens |
| loader of the target | reads its state twice | once | none to speak of |
| tiles nobody touched | not stored, as far as the times show | the same (43 for a whole target without a triangle, hostbuf) | none |
| attachments 1 and 2 | dropped in most passes; the log shows the chains' second one with a store | not stored | none for us |
| programs | his | his or ours | ours are no slower where it can be seen: glass passes of 32 and 34 draws 377 and 418 (joint1 and joint3c, mostly ours, 23 jobs) against 476 and 512 (his, turns, 137 jobs). The turns' clock was not logged, so no gain can be claimed |
| address spaces | one context, two data sets in turns | one for each slot | **none** (vkrows: two devices in turn, a fence each, 20 *less* than one device) |

## 4. Ranked

Gains overlap; they are not to be added up.

| | difference | at most a pass | at most a Settings frame | how sure | smallest experiment |
|---|---|---|---|---|---|
| 1 | **No gaps:** a row of passes kicked together, never waited for one by one | **424 for each gap** | 7 to 11 | **M** (`row`) | done; next `row4`, home's chain of four in one turn, then a whole Settings row, dry, beside iOS (not planned yet) |
| 2 | **Target cut to the pass** | 216 to 330 | 3.2 to 4.9, for 14.9 clearing small passes | M from an idle GPU for 8x9 (`sizes`); I for the rest | done |
| 3 | **A dependent pass holds back its 3D alone** (`hCheckFence3D`), not its TA | 51 to 88 | 0.5 to 1.4 | I, from `row` | `$PVRSP/row3d`, frozen, not pressing |
| 4 | **Fewer kicks:** the small levels of a blur chain as one compute kick | some 40 to 50 a level | 0.4 | M that dispatches are nearly free; S that a level comes out bit for bit | section 8 |
| 5 | Less written for a full-size pass (compression) | part of the 480 of a full store | under 1 ms | S; it is off for him too | one full-size store with and without FBC through `ui_replay`; iOS's shared images could not use it |
| 6 | Rows against twiddled | about 0 | under 0.3 ms | M, coarsely | none |

**What a dependent row needs is seen now.** The kick has two places for a fence. When his submit waits at the pixel stages alone he sets the second, `hCheckFence3D` (+180), and leaves the first, `hCheckFence` (+176), at -1: 12 of 12 kicks. When it waits at every stage, or behind iDroid's barrier, he sets both: 11 of 11. Inside one
submit with a barrier from colour output to pixels he sets neither: the order within the context is enough. So a job of ours that only samples the one before in its pixels can hold back its 3D alone. We have always set the first and never tried the second. That needs its own first run (section 7).

## 5. Our small job against his, field by field (`vkrows/out/calls.log`, `sizes`' job)

**What vkrows gave** (8x9, us a pass, medians of 8 rounds, 396 MHz): six passes in one submit 69; each reading the one before 78; with iDroid's barrier 130; six submits 62; from two devices in turn 55; six dispatches 10; a fence each 99, from two devices 74. At 224x112 10 to 30 more, the dispatches 68. *Expected and wrong:* A 130 to 180 (77 by
its slope), E no less than D. *Says nothing:* waiting at every stage (the submits came too late); two devices without fences (2 changes of 5).

| | his | ours | could cost |
|---|---|---|---|
| context, free lists, data set | the same calls with the same numbers | the same | nothing |
| kick: flags, counts of updates, spill buffer | TA, 3D and partial render 1, one update each, none | the same | nothing |
| data sets | two in turns, kept from job to job | one for each slot, kept | nothing in `sizes`, where each job had its slot; in a row through one slot each TA would wait for the 3D before |
| TA timeline and TA fence | none inside one submit, both on six submits | both, always | nothing: his six submits have them too (62 against 69) |
| check fences | none, or the 3D's alone | none in `sizes` | nothing there; 40 a pass for him where he has them |
| TA command | +0xa4 counts up by two for each use of a data set; +0xa0 is that set's word | +0xa4 is 0, our word set back before each kick | nothing: the same wait, already over |
| 3D command | +0x10 is 0, +0x1f0 08000001; twiddled | +0x10 is 1, +0x1f0 10000001: **three colours in the tile**; rows | three colours: nothing (vkrows2) |
| target's memory | GPU cache mode 3 (0x303) | our process's memory, mode 0 (0x1833), **not cached** | unknown for one tile; more for a full target |
| all other memory | 0x333, 0x303, 0x103 | the same, from the captures | nothing |
| the program | nine taps | iOS's, thirteen; larger | little for 72 pixels |
| **the row** | **behind a long pass: all six wait in the queue** | **the first job on an idle GPU: the way to each job's start may lie between two ends** | **up to all of it** |

**It was the last line** (section 6). The other differences stay as they are listed: real, and without a price that anybody has seen.

## 6. Is our small pass dearer? No

1. **`$PVRSP/vkrows2`, ran 2026-12-24 15:38** (Vulkan alone, 396 MHz, 8 rounds). 8x9, us a pass:

   | | behind a long pass: from its end, over 6 | last end less first, over 5 | from an idle GPU, last less first |
   |---|---|---|---|
   | D, six submits | 73 (62 in vkrows) | 83 (73) | |
   | S, two submits | 84 | 99 | **says nothing:** 4 of 8 rounds |
   | T, with iOS's three colours | **81** | 96 | **says nothing:** 3 of 8 |
   | L, into 780x1740 cleared whole | 500 | 498 | 533 (7 of 8) |

   - **The three colours are not it:** 1 us (-11 to 25). Expected 0 to 20.
   - **The idle start is not decided.** His second submit often returned after the first pass had ended.
   - **Ends come in bunches:** in all 8 rows of T the first small pass is stamped 3 to 9 after the long one. So "last less first" holds six passes and divides by five. The figure from the long pass's end is the one to compare.
   - **Into a full-size target ours is the cheaper one: 392 (`sizes`) against 533,** both from an idle GPU, both last less first. *It may carry:* our job has no overhead of 100 us that every job pays, unless our clear is cheaper by that much more. *It may not carry:* that rows beat his twiddled layout, or that our small passes are as cheap. The two differ in
     layout, in the target's caching, in the number of colours (ours three, his one), in the program, and in the hour. I had expected L - S to be 150 to 250; it is 419, so I do not understand his price of a tile (0.3, ours 0.16).
2. **`$PVRSP/plug`, ran 2026-12-24 16:11** (a7648c1598bf253e4's; 81 submits of ours, 81 pictures right, 396 MHz). OUR six 8x9 jobs behind a long job of ours, eight counted rows. The bar was frozen before:

   | | ours | his T | dearer from | withdrawn up to |
   |---|---|---|---|---|
   | from the long job's end, over 6 | **58** (43 to 68) | 81 | 122 | 101 |
   | last end less first, over 5 | **62** (3 to 74) | 96 | 144 | 120 |

   **Both withdraw it, by the bar as it was frozen. One reservation, found afterwards** (`gputime/pluglate.py`): the start is the long job's own end, and that stamp may be late. Its 3D took 1,640 behind its TA here (1,386 to 2,243) against 1,310 alone in hostbuf: because six TAs run beside it, or because the stamp came late. Charged wholly to the
   six small jobs, they cost **108** each at the median (77 to 200) and not 58. That is under the 122 of "dearer" and over the 101 of "withdrawn". So: nothing here says that we are dearer; the exact price lies between 58 and 108. His figure may have the same fault, which his log does not show. For all nine rows no small job is stamped before the
   long one, which speaks for the 58.

   All six TAs were over before the long job's 3D ended, by 349 at the least, in all nine rows. (So more than four can run ahead; what I took from vkw3 and fence2 is no limit.)

**What the 176 was made of,** from the rows without the long job (two counted, one not: 198, 249, 326):
- *Not our calls:* in both counted rows all six had returned 100 to 200 before the first 3D ended. A call takes 40 (20 to 943) behind another, the first of a row 1,028 (91 to 3,643).
- *TA and 3D take turns:* a TA ends within some 45 of the end of the 3D before it in 9 of 10 cases, and its own 3D ends some 220 later. Behind the long job the TAs are all done early and the 3Ds follow each other at 58. Nothing in our jobs asks for that order; why the GPU keeps it from an idle start is not known.

**What falls away.** The series of our own jobs was to explain 100 us that are not there: arms W (the target cached), N (no TA fence), K (timelines kept) and O (one colour) are off. W may come back for a question of its own, full-size targets in a turn; K saves our CPU's time, not the GPU's.

## 7. One row, one kick after the other: what gaps cost

**The same 8x9 job, by what is around it** [M, `plug`]:

| | a job |
|---|---|
| in a queue that is busy | **58** |
| six kicked together on an idle GPU | 198 to 249 |
| alone, from its call's return to its 3D's end | **360 to 572** |
| and waking us (step4d) | 25 more |
| and its call, if the GPU has slept | some 1,000 in place of 40 |

**So a gap costs 330 to 540,** and up to 1,000 more if the GPU goes to sleep in it. By reckoning alone:

| | Settings, 24.5 passes a frame | home, 7.2 |
|---|---|---|
| every pass waited for: that many gaps | 8.1 to 13.2 ms | 2.4 to 3.9 |
| two rows a frame (SHARED-TARGETS 10): two gaps | 0.7 to 1.1 | 0.7 to 1.1 |
| **saved** | **7 to 12 ms** | **1.7 to 2.8** |

A frame has 8.3. **Passes in turns of their own cannot make 120 in Settings, whatever the CPU does; one turn for a whole row can.** Not in these figures: what a turn costs besides (Vulkan's end, our looks), and that iOS's own work may keep the GPU awake in a gap, which makes the gap cheaper. While Vulkan is held for a turn nothing of iOS's does.

**A fence can bring the gap back inside the row.** Our kick holds a dependent job's TA back until the 3D before it is over: just the taking of turns that costs 200 to 250 from an idle start. fence2 had 601 against 487 for large jobs. The chains are half of all passes, so a row needs the fence on the 3D alone.

**`$PVRSP/row`, ran 2026-12-25 01:55** (198 submits of ours, 198 pictures right, 396 MHz, eight counted rows an arm; `gputime/rowtimes.py`). Eleven recorded jobs in the shape of Settings' row.

| | EACH, waited for | TOGETHER, today's fence |
|---|---|---|
| a pass | 749 (661 to 1,173) | **355** (345 to 388) |
| the row | 8,120 | 3,882 |

**0.47: confirmed by the bar.** *Expected* 550 to 850, 230 to 450 and 0.4 to 0.6: all three came. Two rows of EACH took 1,107 and 1,173; without them its median is 712 and the ratio 0.50. **A gap costs 424,** as `plug` had it (330 to 540): some 390 from a call's return to the end of a small pass and 115 until our next call, less the 60 to 130 the pass costs in a row anyway.

**Did a row run dry?** Not through us: in every row the last of the eleven calls had returned 317 to 1,488 before the FIRST job ended. But the GPU did stand still for the fence, see below.

**What the 3,882 are:**

| stretch | time | |
|---|---|---|
| from the first call's return to the first TA's end | 522 | once a row |
| the large pass, 84 draws | 1,205 | alone 1,162 |
| the six small ones: 224x112, 112x56, 68x72, 34x36 twice, 8x9 | 772 | **129 each**, their waiting in it |
| 178x208, glass | 265 | alone 200 |
| 780x1740, 2 draws | 680 | alone 492 |
| 126x126 | 65 | |
| 780x1740, 11 draws with glass | 344 | alone 276 |

*Expected and wrong:* 60 to 110 for a small one. Stamps of a TA and its 3D often come together, so the table has stretches between jobs, not single 3Ds; medians of parts do not add up to the median of the whole.

**The Settings frame with these prices,** two rows, 24.5 passes:

| | 396 MHz | 587 MHz (land3, land4) |
|---|---|---|
| 15.3 passes up to 40 tiles, at 129 | 2.0 | |
| 3.8 larger small ones, at 265 | 1.0 | |
| 5.4 of full size: one or two like the large pass, one of 680, the rest at 344 | 3.1 to 3.9 | |
| two fronts of 522 | 1.0 | |
| **together** | **7.1 to 7.9** | **4.8 to 6.6** |
| every pass waited for, 24.5 at 749 | 18.4 | 12 to 16 |

**Corrected 2026-12-25: a picture has 3.1 to 3.35 rows live, not two** (CPU-TIME-NOTES.md, section 2), for iDroid cuts iOS's command buffer. That is some 0.6 ms more of fronts at 396 MHz: **7.7 to 8.5, and with the display's pass over 8.3.** The figures here hold only if iDroid does not cut inside a row.

*Measured:* the prices, at 396 MHz, iOS off. *Inferred:* which price each of Settings' passes has (its large pass has 135 draws, ours 84), and the fall with the clock: by the clock alone 0.67, by how the vendor's own passes fell from 396 to 900 MHz 0.87 for small and 0.78 for full-size ones (section 1). His 7.1 are at the same mean clock, with iDroid's barriers and as a sum that counts
overlaps twice. **So by reckoning we are at or under him, and inside 8.3 with the display's pass (0.45). Not to be claimed before a whole row has run beside iOS.** One by one we are not inside it at any clock.

**What the later runs add on time** (2026-12-25, through rimpic2). land5, the first landings: 40 of 40 right, Vulkan held 3.3 ms at the median for one (95 %: 18.4), 657 us of the GPU at 396 MHz for a full-row landing. One full-screen job of ours there took 6.4 ms, over the limit of 5, with nothing wrong in it.
The vendor's work in Settings was 6.8 ms a picture in land5 and 6.5 in land68, with up to 118 and 119 pictures in a second. land68, astc1, capaddr, heap9, lumapic, rimpic and rimpic2 were about pictures, not time: nothing here rests on them.

**What the TA's fence costs, at most.** Eight of the eleven wait, and each one's TA ends right behind the 3D it waited for (3 to 84 at the median), so its 3D could not begin before. If no TA had waited, the ten jobs behind the first would take 1,444 to 1,744 in place of 2,151, for 58 to 108 a small one and the large ones as they are alone. **So `hCheckFence3D` can win 410 to 710 a row
at most, 51 to 88 a waiting pass;** by the stamps no 3D can have run for 390 (75 to 542). In a frame at most 0.8 to 1.4 ms at 396 MHz, 0.5 to 1.2 at 587.
**That does not press.** The frame fits without it by reckoning, the bar of its part B (50 a waiting pass) lies at the lower edge of what is possible at all, and it is a word we never sent. `row3d` stays frozen, for the day a whole row runs beside iOS and the GPU turns out to be what is short.

**Times cannot say whether the 3D's fence holds.** In vkrows' arm H, which used it alone between two devices, a pass is stamped as over before the one it waits for in 18 of 18 rows, by up to 358; one row of Z has it on one device with both fences. So stamps of different address spaces come late, or the fence does not hold. By the kernel's source it holds
(GFX-NOTES). The pair is therefore set in a trap: its source is itself held back behind a long job, so that without a fence the reader must show the old picture.
**That lateness is in every figure here that rests on two stamps** (`plug`, `sizes`, vkrows), up to some 60 a job for a row of six, **in either direction:** a late last stamp makes a row look longer, a late first one shorter (section 6, `plug`).

## 8. The blur chain as one compute kick, on paper

**What the GPU needs.** vkrows: a dispatch in a row costs nothing beside its pixels, a pass 62 to 78. But for its pixels a dispatch costs more: at 224x112 66 for 25,088, **2.6 for each thousand; his pass some 0.5** (nine taps both). iOS's own program in our pass took 5.5 a thousand. So compute is taken at 2.6 to 5.5, and one kick of it at 70 (rows of one
dispatch: 53 to 101). *Not explained:* a single dispatch of 224x112 cost only 10 more than one of 8x9 (75 against 65), so part of the 2.6 may be the barrier's where there is more to write. The large levels may then be cheaper than the table says.

| chain | pixels | as passes, his price | as passes, ours in a busy queue (58) | as one compute kick |
|---|---|---|---|---|
| 512x224, all six | 152,880 | 490 | 420 to 1,170 | 470 to 910: **no gain shown** |
| its last four (128x56 and smaller) | 9,520 | 280 | 235 to 285 | **95 to 120** |
| 68x72, four | 6,498 | 280 | 235 to 265 | **85 to 105** |
| 104x32, three | 4,368 | 210 | 175 to 200 | **80 to 95** |

**So the small levels, not the chain:** the two largest levels of 512x224 stay passes. Together some 0.4 ms a frame [I]. The 1.5 that stood here rested on 176 a pass. **So it is worth little for its work, as long as the passes are kicked in a row.**

**Which programs can go.**
- `variable_blur_downsample` (5,708 recorded draws, all levels of the chains): yes, by reading. One draw, one level read by a nearest sampler, no derivatives, nothing blended, target cleared. To be held for every draw: the rectangle covers the whole target, for a dispatch has no clear.
- `variable_blur_clamp_downsample` (305): could, its source has one level, so the derivatives choose nothing. But 224x112 is dearer as compute.
- `narrow_blur_*` (808): not looked at for this; large targets, so no gain expected.
- `variable_blur_frag_lph`: no, it blends into a target it loads. `filter_blur_fragment`: nobody has read it.

**What we know of a compute kick** (COMPUTE-NOTES): our own stream, shared-data programs and command ran right on the phone (luma1, 8,192 of 8,192), with a picture read. Decoded: groups, threads, threadgroup memory, the barrier between dispatches, one to nine DMAs. **Missing:**
1. *Writing a picture.* No capture has a storage image, nor a level of one, nor BGRA8. This decides everything: our target is iOS's own format.
2. *More than three dispatches in a kick.* Refused by us; he sent six here, in one kick.
3. *The program.* iOS's pixel program would have to be compiled as a kernel, with the coordinates computed. We have no compiler of our own for kernels.
4. *Bit for bit.* The rounding of a storage write against that of the tile's store. If they differ, the way is dead under our bar.
5. *Order with the passes around it.* A compute kick has a check fence of its own; the next pass would hold back its 3D for it.

**`$PVRSP/capwrite`, ran 2026-12-24** (source `pvr/capwrite/`; the vendor's driver, no submit of ours; 49 jobs: 6 PASS, the query among them, 12 DIFFERENT, 31 SKIP). A kernel and a pass write the same function, every byte compared.
- **Where a kernel may write:** only through an RGBA8 view, only in the driver's own layout. Not through a BGRA8 view, and not into rows: so never into a shared target of iOS's, only into the chains in its heaps.
- **The bytes:** the plain slopes are the same at all four sizes. The rest differs by 1 at most: 383 of 16,384 pixels (all half floats), 12,115 (the places where a byte changes), 517 to 821 in the chains of 512x224, 21 in 68x72's.
- **By the bar the way is dead for bit for bit, unless the kernel rounds itself.** What the difference is, reckoned afterwards on paper: **the pass rounds its colour to half first, to the nearest, and then to the byte; the kernel's write goes from the full float to the byte.** That gives 383 of 383, and 8,128 of 8,128 in the one channel that was counted by itself; for all of the second picture 12,127
  against 12,115, so 12 pixels are not explained. A kernel that rounds to half before it writes should then agree, and iOS's own program ends in halves anyway [S]. Not tried.
- Six dispatches in one kick ran, and drew what two to five did but for that rounding.

**Closed here.** Some 0.4 ms a frame does not pay for it as long as a row is kicked together. If somebody takes it up: the rounding first, by the same package with one line more in the kernel.

## 9. Not checked
- What makes up his 240 a small pass in iOS: 78 the pass and 52 the barrier in vkrows; the rest (timestamps, other work beside it, the interruptions) is not taken apart.
- The clock during turns: the step runs did not log it. In joint1 and later it is one median a second, not the clock of a job.
- What two more full-size passes of a Settings frame draw: run1 does not have that page's rows with 68x72 and 178x208, so the budget's full-size part rests on the kinds joint1, joint3c, kinds1 and joint4 drew.
- Whether the timestamps' 1.25 falls evenly on small and large passes (section 1 has the bound).
- Memory traffic: no counter was read.
