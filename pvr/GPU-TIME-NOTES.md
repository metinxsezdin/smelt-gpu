# Where the GPU's time goes: our passes against the vendor's (2026-12-24)

By reading logs and source alone: no phone, no build, no test run. Scripts: `$PVRSP/hybrid/sources/gputime/`. Runs: joint1, joint3c, kinds1, joint4, step3j, step3k, step4d, vtimes1, vkw3.
**[M]** measured, **[I]** inferred from measurements or source, **[S]** supposed. Times in us unless said otherwise; "3D" is the kernel's 3D end less its TA end; "front" is the TA's end less the kick's return.

## 0. In short

1. **The 554 and the 292 do not measure the same thing.** 554 is one job alone, from the kick's return to our waking. For step4d's turns (16 draws) that is some 460 of front, **62 of 3D** and 25 of waking [M]. 292 is the vendor's busy time over passes of
   which four in five are tiny.
2. **The same pass, alone, at the same clock, costs him what it costs us** [M]: home's pass 542 against our 590, the display's pass 917 against our 854 (section 2). There is no gap of 1.9 in the drawing.
3. **His 292 is mostly a fixed price for each pass, not drawing.** A pass of 1 tile and one of 130 tiles cost him the same 220 to 240, at 396 MHz nearly as at 1,094 [M]. The small passes have 5 % of the tiles and take 63 % of his time.
4. **So the reckoning of 11.6 ms is wrong**, for it charges the front to each pass. In a row, with small targets, a Settings frame should cost us **1.5 to 5.2 ms against his 7.1** [I, S]; both also have the display's pass (some 0.45). That needs two things nobody has shown: that a small
   target is cheap, and that a pass may start behind the one it samples without waiting for it.

**Expected before it was counted.** The first tables were looked at without an expectation written down: that rule was broken. For the matched pairs and the budget one was written first (`EXPECT.txt`), when the single medians had been seen:

| | expected | came out |
|---|---|---|
| home's pass, ours over his | 0.9 to 1.2 | 1.09 |
| the display's pass | 0.8 to 1.1 | 0.93 |
| Settings' pass of some 135 draws, both on a busy phone | 0.8 to 1.3 | 1.02 as logged, 1.28 with his timestamps' cost taken off |
| a Settings frame of ours in a row, without the display's pass | 3 to 5 ms | 1.5 to 5.2: a wider range |
| small passes | under 5 % of the tiles, over half of his time | 4.9 %, 63 % |

## 1. The vendor's price

**What is in the figures.**
- *iDroid's line a second* (7.11 ms a frame): the sum over iOS's command buffers of end less start, each from top of pipe to bottom of pipe [source]. The display's own pass is **not** in it [I: in quiet seconds the line has one pass of 16 to 18 draws a command buffer]; it adds 443 at the median (10 to 90 %: 282 to 727).
- *vtimes1's time a pass*: bottom to bottom. What lies between two passes is in neither: 67 a pass in the busy seconds.
- *The timestamps themselves cost.* In 78 busy seconds the sampled command buffers took **1.25 times** as long a pass as all of that second did (10 to 90 %: 1.09 to 1.41). So every time a pass from that log is too high by about a quarter.

**A price that adds up**, from the 1,282 sampled command buffers of the busy seconds. Each pass gets its own time and 67 for what lies between; all is scaled by 0.76 so that the sum is the 7.11 ms. Supposed: that the timestamps' cost falls evenly.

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
- *Two causes in metal2vulkan's source* [I, not tried]: a barrier from all commands to all commands around every pass, so that its vertices wait for the last pass's pixels; and 4,563 of 12,965 passes, the later levels of the chains, were interrupted once, that is ended and begun again.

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
- **The 3D goes by the pixels drawn and stored.** Loaded tiles that nobody touches cost next to nothing.
- **In a row the front is hidden** (vkw3, 396 MHz, a loading composite): the TAs of four jobs ended within 6 to 16 of each other while the first 3D ran; 3Ds ended 426 to 563 apart. The fifth or sixth TA ended only once the first 3D was over, so some four run ahead.

**The same pass, both drivers:**

| | the vendor | ours |
|---|---|---|
| home, 16 to 18 draws, 396 MHz, alone | **542** (525 to 545; 81 passes in 7 s of vtimes1, by the line a second) | **590** to the 3D's end (414 to 750; 100 jobs), of it 3D 69 |
| the display's pass, 396 MHz, alone | **917** (871 to 1,032; 21; with timestamps) | **854** (736 to 1,322; 86), of it 3D 524 |
| Settings, 130 to 139 draws, busy phone | 905 (633 to 1,531; 148; with timestamps), 724 if they cost 1.25 | 3D 926 (460 to 1,517; 85, beside his own work) |

His begins at the top of the pipe, ours at the kick's return, so they differ by what lies between those two. The third pair is matched by place in the row and size, not by name: his log has no names. In the recording run1 that pass has 135 draws.

**The frame, anew.** Full-size passes by what their kinds cost alone or in the best tenth (low), and at the median beside iOS (high): 0.9 to 2.7 ms. 19.1 small ones at 30 to 130 (what the package `sizes` expects; the small loading passes above fit it): 0.6 to 2.5 ms. **Together 1.5 to 5.2.**
If each small pass had to wait for the one it samples, some 300 of front would come back for each: up to 6 ms more, and we would be no better than he is.

## 3. What our job does that his does not

`uiwhole.rs` gives a reason for each word of ours that differs from a captured job of the same pass (34 in the commands, 22 in the stream, for one draw). Read for cost, not run again:

| | his | ours | cost |
|---|---|---|---|
| kicks | one for each render | the same | none |
| TA and 3D of neighbours | may overlap; his small passes look as if they do not | waited for one by one today; overlapping in vkw3 | **the front, some 460** |
| target | as large as the pass | in shadow runs always 780x1740, and a clear fills all of it | **some 350 to 450 for a small clearing pass** |
| compression (FBC) | off for iOS's targets, for they have the feedback loop's usage (UICAP-NOTES 7) | off | no difference |
| layout | twiddled; in rows where the image is shared | rows | none seen: his frame took 6.81 ms with shared images in rows (step3k), 6.85, 6.73 and 7.11 without (joint1, joint3c, vtimes1) |
| size of the render | rounded up to 8: 784x1744 | exact | none to speak of |
| partial render, its buffer, its program | there, not used | not there | none unless one happens |
| loader of the target | reads its state twice | once | none to speak of |
| tiles nobody touched | not stored, as far as the times show | the same (43 for a whole target without a triangle, hostbuf) | none |
| attachments 1 and 2 | dropped in most passes; the log shows the chains' second one with a store | not stored | none for us |
| programs | his | his or ours | none seen: the 16-draw pass 64 (joint1, joint3c, ours) against 60 (his, turns) |
| address spaces | one context, two data sets in turns | one for each slot | **not known**: it is in vkw3's distances but cannot be taken out |

## 4. Ranked

Gains overlap; they are not to be added up.

| | difference | at most a pass | at most a Settings frame | how sure | smallest experiment |
|---|---|---|---|---|---|
| 1 | **Do not wait for each job:** kick in a row | some 480 (front and waking) | some 10 of the reckoned 11.6 ms | M for one pass, repeated (vkw3); S for a mixed row | none needed for the principle; a mixed row comes with 3 |
| 2 | **Target cut to the pass** | 350 to 450, for 14.9 clearing small passes | 5 to 6.5 ms | I: small loading passes show 37 to 87 already | **`$PVRSP/sizes`, ready, iOS off** |
| 3 | **A pass starts behind the one it samples without waiting for its end.** This is what takes us below him | 170 to 250, for some 19 passes | 3 to 4.5 ms below his 7.1 | S | six levels of a recorded chain, each sampling our target of the one before, kicked in a row against one by one: pictures equal, 3D ends compared. iOS off |
| 4 | One address space for a row in place of one a slot | not known | not known | S | the same row twice, in one slot's space and in six; after 3 |
| 5 | Less written for a full-size pass (compression) | part of the 480 of a full store | under 1 ms | S; it is off for him too | one full-size store with and without FBC through `ui_replay`; iOS's shared images could not use it |
| 6 | Rows against twiddled | about 0 | under 0.3 ms | M, coarsely | none |

**For 3, two things may go wrong.** Pictures are mapped incoherent (0x303), and it was never shown that a job sees what the job right before it, in another address space, has just written: land1's three were 47 to 54 ms apart. And our kick may have to name the earlier 3D's fence; whether the front then still runs ahead is exactly what the experiment has to show.

**`sizes` decides 2 and one more thing:** if the small jobs come out at 200 and more in a row, the fixed price is the firmware's and not his barriers', and then only fewer kicks help.

## 5. Not checked
- Whether the barriers and the interruption are his fixed price: read in the source, not tried. No capture of ours has iDroid's own rows of passes with times.
- The clock during turns: the step runs did not log it. In joint1 and later it is one median a second, not the clock of a job.
- What two more full-size passes of a Settings frame draw: run1 does not have that page's rows with 68x72 and 178x208, so the budget's full-size part rests on the kinds joint1, joint3c, kinds1 and joint4 drew.
- Whether the timestamps' 1.25 falls evenly on small and large passes.
- Memory traffic: no counter was read.
