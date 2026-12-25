vkrows2: did our small pass cost 176 us because of our job, or because of how the row was measured? Vulkan alone again, iOS off, NO SUBMIT OF OURS. NOT run yet; expectations and bars were written before any run.
Source: pvr/vkrows/ (vkrows.c --second, read2.py). Why: pvr/GPU-TIME-NOTES.md, section 6.

WHY. vkrows: his 8x9 pass costs 62 to 78 us in a row. `sizes`: ours 176. But his rows waited in the queue behind a long pass (the plug); ours began on an idle GPU, and were measured from the end of the first
job to the end of the last. By words and calls nothing in our job explains 100 us. So first his passes are measured our way, and iOS's three colours, which ours has, are tried with them.

THE ARMS, six passes each, none reads another; a capital letter: behind the plug; a small one: without it, the GPU idle before, as in `sizes`
  D     six submits, as in vkrows: does this run agree with that one?
  S s   TWO submits: the first pass alone, whose end is the row's beginning, then the other five. His six submits take the CPU some 300 us each (vkrows' times of sending), so from an idle GPU they would
        measure the CPU; our kicks take 15 to 25. A row counts only if its last submit had returned 50 us before the first pass ended.
  T t   as S, with iOS's three colours: the first stored, RGBA16F and R32F in the tile alone, all cleared
  L l   as S, into a target of 780x1740 cleared whole, the draw in its corner (8x9 only): `sizes` had 392 for ours
At 8x9 and 224x112. Nine rounds of 12 rows, forwards and backwards in turn, round 0 not counted. The clock is read before and after each row.

EVERY SUBMIT, all Vulkan's, none waited for longer than 500 ms, no retry: 2 at the start; to 22 for the plug (4 loops, doubled, each twice, until it takes 3 ms, none over 10); 9 rounds of 7 plugs, 12 single
passes (D) and 20 of S, T, L = 351; 24 looks (after each row of round 0 and round 8, its pictures copied and cleared). Together at most 399, some 5 s. A wrong picture ends it (exit 5), a fence later than
500 ms ends it at once (exit 4).

EXPECTED at 396 MHz, 8x9, end to end: D 60 to 90 (73 before); S 60 to 90; s and t 70 to 140: I am not sure that the idle start makes much of it; T - S 0 to 20; L - S 150 to 250.

THE BARS (8x9, 396 MHz, 5 rounds of 8 at least). "We are dearer for each small pass" is said only of the same start on both sides.
  FROM AN IDLE GPU, end to end. Ours: 176 (`sizes`, three colours). His for the same: t.
    t up to 117 (ours is 1.5 times his and more)      CONFIRMED: we are dearer; our own series follows ($PVRSP/plug, then GPU-TIME-NOTES section 6)
    t 141 and more (ours is 1.25 times his at most)   WITHDRAWN: his pass costs as much when it is measured as ours was
    between                                           not decided
    It counts only if D, end to end, is 50 to 100 as in vkrows (73), and the clock is 396: `sizes` ran at another hour.   s says the same with one colour: if s is low and t high, it is the three colours
  BEHIND A LONG PASS, the queue already busy, end to end. His: S, and T with three colours. Ours was never measured so: $PVRSP/plug does it. Its figure 1.5 times T and more CONFIRMS that we are dearer,
    up to 1.25 times WITHDRAWS it, between is not decided. This start is the one a frame has, so it weighs more than the other.
  T - S (behind the plug)  40 and more: the three colours cost him that.   Up to 15: not it.   Between: a part
  a picture wrong: nothing is learned
NOT SHOWN by it: anything of our own driver; whether our target's uncached mapping costs us (his is cached): an arm of our own series; what iOS beside it adds; clocks above 396 MHz.

RUN (coordinator only, iOS off, the phone locked): sh $PVRSP/vkrows2/run.sh     once.
