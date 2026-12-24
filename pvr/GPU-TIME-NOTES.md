# Where the GPU's time goes: our passes against the vendor's (2026-12-24)

By reading logs and source alone: no phone, no build, no test run. Scripts: `$PVRSP/hybrid/sources/gputime/`. Runs: joint1, joint3c, kinds1, joint4, step3j, step3k, step4d, vtimes1, vkw3, fence2, and `sizes`, which ran while this was being written.
**[M]** measured, **[I]** inferred from measurements or source, **[S]** supposed. Times in us unless said otherwise; "3D" is the kernel's 3D end less its TA end; "front" is the TA's end less the kick's return.

## 0. In short

1. **The 554 and the 292 do not measure the same thing.** 554 is one job alone, from the kick's return to our waking. For step4d's turns (16 draws) that is some 460 of front, **62 of 3D** and 25 of waking [M]. 292 is the vendor's busy time over passes of
   which four in five are tiny.
2. **The same pass, alone, at the same clock, costs him what it costs us** [M]: home's pass 542 against our 590, the display's pass 917 against our 854 (section 2). There is no gap of 1.9 in the drawing.
3. **His 292 is mostly a fixed price for each pass, not drawing.** A pass of 1 tile and one of 130 tiles cost him the same 220 to 240, at 396 MHz nearly as at 1,094 [M]. The small passes have 5 % of the tiles and take 63 % of his time.
4. **We have the same kind of fixed price** [M, `sizes`]: in a row an 8x9 pass in a target of its own size costs us **176** at the mean, one tile and all. So the 30 to 130 that this file first reckoned with for small passes was wrong.
5. **The reckoning of 11.6 ms is still too high,** for it charges the front to each pass. In a row, with small targets, a Settings frame should cost us **4.7 to 7.6 ms against his 7.1** [I]: about level with him, not below. Both also have the display's pass (some 0.45). Ours is reckoned mostly at 396 MHz, his ran at a mean near 600.
6. **To get below him the fixed price has to fall, or the number of kicks.** What it consists of nobody knows yet; section 5 has the run that separates it.

**Expected before it was counted.** The first tables were looked at without an expectation written down: that rule was broken. For the matched pairs and the budget one was written first (`EXPECT.txt`), when the single medians had been seen:

| | expected | came out |
|---|---|---|
| home's pass, ours over his | 0.9 to 1.2 | 1.09 |
| the display's pass | 0.8 to 1.1 | 0.93 |
| Settings' pass of some 135 draws, both on a busy phone | 0.8 to 1.3 | 1.02 as logged, 1.28 with his timestamps' cost taken off |
| a Settings frame of ours in a row, without the display's pass | 3 to 5 ms | 1.5 to 5.2 with small passes at 30 to 130, as `sizes` expected; **4.7 to 7.6 with what `sizes` then measured** |
| small passes | under 5 % of the tiles, over half of his time | 4.9 %, 63 % |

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

**In a row, `sizes`** (iOS off, 396 MHz throughout, six jobs a row, each in an address space of its own, four counted rows an arm). A row's sum over its five distances is used, for two fences often end together and single distances run from 3 to 515:

| | mean a job | the four rows |
|---|---|---|
| 8x9 in a target of 780x1740 | 392 | 377 to 420 |
| 8x9 in a target of 8x9 | **176** | 152 to 226 |
| 224x112 in its own | 315 | 291 to 342 |

- 1,374 more tiles cost 216: **0.16 a tile.** So 224x112's 28 tiles are 4 of its 139 more, and the rest is its 25,088 blurred pixels, some 5.4 for each thousand.
- **Correction:** the 43 to 90 of 3D that a cheap job shows alone is not its price in a row. What lies between two jobs hides in the front when a job is alone. The same holds for hostbuf's 43: it is one address space, but no row.

**Waiting for the pass before by a fence** (fence2, one run of six jobs each way): the row's sum is 599 a job with the fence and 628 without, or 477 without its last distance of 1,233. So it costs **between nothing and 120 a pass**; one run does not say more.

**The frame, anew.** Small passes: 10.6 of up to 4 tiles at 176, 4.7 of 5 to 40 at 176 to 315, 3.8 larger ones at 176 to 420 (for their pixels, supposed): 3.4 to 4.9 ms. Full-size ones: the cheap ones at the fixed price, the others by what their kinds cost alone or in the best tenth (low) or at the median beside iOS (high): 1.3 to 2.7 ms.
**Together 4.7 to 7.6**, and up to 2.3 more if every small pass waits by a fence.

## 3. What our job does that his does not

`uiwhole.rs` gives a reason for each word of ours that differs from a captured job of the same pass (34 in the commands, 22 in the stream, for one draw). Read for cost, not run again:

| | his | ours | cost |
|---|---|---|---|
| kicks | one for each render | the same | none |
| TA and 3D of neighbours | may overlap; his small passes look as if they do not | waited for one by one today; overlapping in vkw3 | **the front, some 460** |
| target | as large as the pass | in shadow runs always 780x1740, and a clear fills all of it | **216 for a small clearing pass** (`sizes`) |
| compression (FBC) | off for iOS's targets, for they have the feedback loop's usage (UICAP-NOTES 7) | off | no difference |
| layout | twiddled; in rows where the image is shared | rows | none seen: his frame took 6.81 ms with shared images in rows (step3k), 6.85, 6.73 and 7.11 without (joint1, joint3c, vtimes1) |
| size of the render | rounded up to 8: 784x1744 | exact | none to speak of |
| partial render, its buffer, its program | there, not used | not there | none unless one happens |
| loader of the target | reads its state twice | once | none to speak of |
| tiles nobody touched | not stored, as far as the times show | the same (43 for a whole target without a triangle, hostbuf) | none |
| attachments 1 and 2 | dropped in most passes; the log shows the chains' second one with a store | not stored | none for us |
| programs | his | his or ours | ours are no slower where it can be seen: glass passes of 32 and 34 draws 377 and 418 (joint1 and joint3c, mostly ours, 23 jobs) against 476 and 512 (his, turns, 137 jobs). The turns' clock was not logged, so no gain can be claimed |
| address spaces | one context, two data sets in turns | one for each slot | **not known**: it is in every row of ours. Against it: he has one and pays as much (section 5) |

## 4. Ranked

Gains overlap; they are not to be added up.

| | difference | at most a pass | at most a Settings frame | how sure | smallest experiment |
|---|---|---|---|---|---|
| 1 | **Do not wait for each job:** kick in a row | some 370 for a cheap pass (545 to 176) | some 9 against waiting for each | M (vkw3, `sizes`), iOS off; S for a mixed row | a mixed row, when the landings have one |
| 2 | **Target cut to the pass** | 216 | 3.2, for 14.9 clearing small passes | **M** for 8x9 (`sizes`); I for the others | done |
| 3 | **The fixed price between two jobs,** some 150 to 170 of the 176 | that much | 3.7 to 4.2 if all of it went, which it will not | M that it is there; S what it is | **the run in section 5, Vulkan alone** |
| 4 | **Fewer kicks:** a blur chain as one compute kick with a dispatch for each level | the fixed price for each level but the first | 1.4 to 1.6: 12.4 passes in 2.85 chains a frame | S. Several dispatches with barriers in one kick are decoded (COMPUTE-NOTES); that a level written so equals the pass's was never tried | the same run's last arm |
| 5 | Less written for a full-size pass (compression) | part of the 480 of a full store | under 1 ms | S; it is off for him too | one full-size store with and without FBC through `ui_replay`; iOS's shared images could not use it |
| 6 | Rows against twiddled | about 0 | under 0.3 ms | M, coarsely | none |

**What a dependent row still needs.** Pairs where the second pass samples the first one's picture came out right with a fence in place of the CPU's wait: 24 of 24 (fen1 to fen4, iOS on). That fence (`hCheckFence`) holds the TA back too. The kick has a second place, `hCheckFence3D` (GFX-NOTES), which by its name holds the 3D alone; the
vendor left both at -1 in every capture and we never set it. Longer dependent rows, and a second pass that LOADS the first one's target, were not run.

## 5. What is in the fixed price, and what separates it

| suspect | what the logs say | |
|---|---|---|
| setting up tiles | 0.16 a tile | **out** |
| writing the target back | 8x9 has one page; what a flush of the whole cache costs, whatever is in it, is not known | open |
| the context, written away and read back | in 110 jobs of one session the GPU wrote the fragment context's page once (sess2) | writing: unlikely; reading: open |
| change of address space (page tables, TLB) | each of our jobs has its own. **Against it:** he has one, and his 8x9 is 256 at the median as logged, some 200 without the stamps | open, not likely all of it |
| the firmware between two kicks | fits both drivers, and that his price hardly falls as the clock goes up | **most likely** [S] |

Not comparable to the letter: his figure has his barriers in it, a mean clock near 600 and other work beside it; ours neither.

**The run** (proposed by a7648c1598bf253e4, with arms added here): Vulkan alone, no submit of ours, iOS off, dark, 396 MHz. Rows of six passes, 8x9 and 224x112, clear and one draw; the last fence less the first over five, rows counted as in `sizes`. The arms take turns.

| arm | against | tells |
|---|---|---|
| A. six passes in one submit, none reads another, no barrier | `sizes` cut (176, 315) | the price in one address space and one context |
| B. the same, each reads the one before, barrier from pixels to pixels | A | reading |
| C. B with a barrier from all commands to all | B | iDroid's barriers: what he could save |
| D. A as six submits | A | the submit |
| E. D from two `VkDevice`s in turn | D | **the change of address space and context,** without a line of ours |
| F. six dispatches with barriers in one submit, the same sizes | B | whether fewer kicks help (rank 4) |

A, B, C and F need a stamp at both ends of the row and none between; D and E have their fences. **Bars, before any run:** E over D by 80 or more: the address space or the context is most of it, and a second set of places in one address space is worth building. E within 30 of D, and A at 130 or more: it is the price of a pass, and only F or fewer passes help. Between: both.
A under 80 while E is within 30 of D: it is something of *our* job, and then the words are to be compared again. F under half of B: rank 4 is worth a design. **Expected:** A 130 to 180, B as A, C 30 to 100 more, D as A, E 0 to 50 more, F under 60.
To be checked first: that two `VkDevice`s really get two address spaces (one capture of the calls says it), and that the driver does not join passes of arm A. It needs a program built and a run: neither was begun.

## 6. Not checked
- Whether the barriers or the firmware make his fixed price: read in the source, not tried. No capture of ours has iDroid's own rows of passes with times.
- The clock during turns: the step runs did not log it. In joint1 and later it is one median a second, not the clock of a job.
- What two more full-size passes of a Settings frame draw: run1 does not have that page's rows with 68x72 and 178x208, so the budget's full-size part rests on the kinds joint1, joint3c, kinds1 and joint4 drew.
- Whether the timestamps' 1.25 falls evenly on small and large passes (section 1 has the bound).
- Memory traffic: no counter was read.
