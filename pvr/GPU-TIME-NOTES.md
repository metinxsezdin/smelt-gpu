# Where the GPU's time goes: our passes against the vendor's (2026-12-24)

By reading logs and source alone: no phone, no build, no test run. Scripts: `$PVRSP/hybrid/sources/gputime/`. Runs: joint1, joint3c, kinds1, joint4, step3j, step3k, step4d, vtimes1, vkw3, fence2, and `sizes`, which ran while this was being written.
**[M]** measured, **[I]** inferred from measurements or source, **[S]** supposed. Times in us unless said otherwise; "3D" is the kernel's 3D end less its TA end; "front" is the TA's end less the kick's return.

## 0. In short

1. **The 554 and the 292 do not measure the same thing.** 554 is one job alone, from the kick's return to our waking. For step4d's turns (16 draws) that is some 460 of front, **62 of 3D** and 25 of waking [M]. 292 is the vendor's busy time over passes of
   which four in five are tiny.
2. **The same pass, alone, at the same clock, costs him what it costs us** [M]: home's pass 542 against our 590, the display's pass 917 against our 854 (section 2). There is no gap of 1.9 in the drawing.
3. **His 292 is mostly a fixed price for each pass, not drawing.** A pass of 1 tile and one of 130 tiles cost him the same 220 to 240, at 396 MHz nearly as at 1,094 [M]. The small passes have 5 % of the tiles and take 63 % of his time.
4. **In a row our small pass costs 176 [M, `sizes`], his 62 to 78 [M, vkrows], both at 396 MHz.** But the two rows were not measured alike: his waited behind a long pass, ours began on an idle GPU. Neither the kick nor the job's words explain 100 us (section 5), and iOS's three colours are not it. **So "we are dearer for each small pass" is not shown;** one run of ours behind a long job decides it (section 6).
5. **The change of address space is not it, and iDroid's barrier costs him 52 a pass** [M, vkrows].
6. **The reckoning of 11.6 ms is too high,** for it charges the front to each pass. In a row, with small targets, a Settings frame should cost us **4.7 to 7.6 ms against his 7.1** [I] at 176 a small pass. At his 62 to 78 it would be some 2 ms less.
7. **The small levels of the blur chains as compute** would save 0.4 to 0.5 ms a frame at his price, 1.5 at ours (section 7) [I].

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
| address spaces | one context, two data sets in turns | one for each slot | **none** (vkrows: two devices in turn, a fence each, 20 *less* than one device) |

## 4. Ranked

Gains overlap; they are not to be added up.

| | difference | at most a pass | at most a Settings frame | how sure | smallest experiment |
|---|---|---|---|---|---|
| 1 | **Do not wait for each job:** kick in a row | some 370 for a cheap pass (545 to 176) | some 9 against waiting for each | M (vkw3, `sizes`), iOS off; S for a mixed row | a mixed row, when the landings have one |
| 2 | **Target cut to the pass** | 216 | 3.2, for 14.9 clearing small passes | **M** for 8x9 (`sizes`); I for the others | done |
| 3 | **The fixed price of a small pass,** ours 176 against his 62 to 78 | some 100, if it is our job and not the way it was measured | some 2 | M both; S why | **`$PVRSP/plug`** (section 6), then our own series |
| 4 | **Fewer kicks:** the small levels of a blur chain as one compute kick | the price of each level but one | 0.4 to 0.5 at his price, 1.5 at ours | M that dispatches are nearly free (10 a pass in a row of six, slope 0); S that a level comes out bit for bit | section 7 |
| 5 | Less written for a full-size pass (compression) | part of the 480 of a full store | under 1 ms | S; it is off for him too | one full-size store with and without FBC through `ui_replay`; iOS's shared images could not use it |
| 6 | Rows against twiddled | about 0 | under 0.3 ms | M, coarsely | none |

**What a dependent row needs is seen now.** The kick has two places for a fence. When his submit waits at the pixel stages alone he sets the second, `hCheckFence3D` (+180), and leaves the first, `hCheckFence` (+176), at -1: 12 of 12 kicks. When it waits at every stage, or behind iDroid's barrier, he sets both: 11 of 11. Inside one
submit with a barrier from colour output to pixels he sets neither: the order within the context is enough. So a job of ours that only samples the one before in its pixels can hold back its 3D alone. We have always set the first and never tried the second. That needs its own first run.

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

By this the likeliest cause is the last line [S]. Against it: `sizes`' distances do not show three quick ones and then a gap, as four TAs ready together would. The kernel also reports ends in bunches: up to 200 apart, 40 a job over a row.

## 6. Taking them off one by one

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
2. **`$PVRSP/plug`** (a7648c1598bf253e4's, not built yet): OUR six 8x9 jobs behind a long job of ours. **The bar:** from the long job's end, over six, 122 and more confirms that we are dearer (1.5 times his 81), 101 and less withdraws it (1.25 times); last less first over five, 144 and 120 against his 96. Both must agree. Eight counted rows, for his own
   rows run from 81 to 163 and four of them would give any median between.
3. **Only if that confirms it:** each arm the row of 2 with one thing changed, no new encoding. 9 rounds of 7 submits an arm: **63 each, 189 for the three,** and 63 for the row of 2 again beside them. The limits are the same, and the first picture that is not Vulkan's ends it.

| arm | changed | field |
|---|---|---|
| W | the target mapped with GPU cache mode 3, as his | mapping flags 0x1833 to 0x1b33 |
| N | no TA fence, no TA timeline | `tl_ta` -1, as his kicks inside one submit |
| K | the timelines kept from job to job | `SMELT_UI_TIMELINES=1`, there already |

With W the CPU has to see what the GPU's cache holds: the picture is compared only after an invalidate, and a difference there is W's own finding, not a dropped job.

## 7. The blur chain as one compute kick, on paper

**What the GPU needs.** vkrows: a dispatch in a row costs nothing beside its pixels, a pass 62 to 78. But for its pixels a dispatch costs more: at 224x112 66 for 25,088, **2.6 for each thousand; his pass some 0.5** (nine taps both). iOS's own program in our pass took 5.5 a thousand. So compute is taken at 2.6 to 5.5, and one kick of it at 70 (rows of one
dispatch: 53 to 101). *Not explained:* a single dispatch of 224x112 cost only 10 more than one of 8x9 (75 against 65), so part of the 2.6 may be the barrier's where there is more to write. The large levels may then be cheaper than the table says.

| chain | pixels | as passes, his price | as passes, ours (176) | as one compute kick |
|---|---|---|---|---|
| 512x224, all six | 152,880 | 490 | 1,130 and more | 470 to 910: **no gain shown** |
| its last four (128x56 and smaller) | 9,520 | 280 | 710 | **95 to 120** |
| 68x72, four | 6,498 | 280 | 705 | **85 to 105** |
| 104x32, three | 4,368 | 210 | 530 | **80 to 95** |

**So the small levels, not the chain:** the two largest levels of 512x224 stay passes. Together 0.4 to 0.5 ms a frame at his price, 1.5 at our 176. If ours come down to his price, this is worth little for its work.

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

**The first step, no submit of ours: `$PVRSP/capwrite`, built, not run** (source `pvr/capwrite/`). A kernel writes BGRA8 levels and a pass draws the same function; every byte is compared, among them all 16,384 half floats from 0 to 2 and the 255 places where a byte changes. In rows and in the driver's own layout, through a BGRA8 view and
through an RGBA8 one, 1 to 6 dispatches. It answers 1, 2 and 4. The gain is three times as large if our passes stay dear, so its use waits for section 6.

## 8. Not checked
- What makes up his 240 a small pass in iOS: 78 the pass and 52 the barrier in vkrows; the rest (timestamps, other work beside it, the interruptions) is not taken apart.
- The clock during turns: the step runs did not log it. In joint1 and later it is one median a second, not the clock of a job.
- What two more full-size passes of a Settings frame draw: run1 does not have that page's rows with 68x72 and 178x208, so the budget's full-size part rests on the kinds joint1, joint3c, kinds1 and joint4 drew.
- Whether the timestamps' 1.25 falls evenly on small and large passes (section 1 has the bound).
- Memory traffic: no counter was read.
