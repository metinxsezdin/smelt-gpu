vkrows: what is in the fixed price of a small pass? Rows of six small passes of the VENDOR's driver (Vulkan), iOS off. NO SUBMIT OF OURS. NOT run yet; the expectations and the bars were written before any run.
Source: pvr/vkrows/ (vkrows.c, four shaders, make.sh, read.py). Why: pvr/GPU-TIME-NOTES.md, section 5.

WHY. `sizes`: one more 8x9 pass of ours in a row costs the GPU 176 us at 396 MHz, one tile and all; 1,374 more tiles only 216. His small passes in iOS cost him about as much. Is it the change of address
space (each of our jobs has its own), his barriers, or the price of any pass? Only the first can be built away in our session, only fewer passes help against the last.

A ROW. One long pass over 780x1740 (the plug, 3 to 10 ms), then the six small passes, sent while it runs, so that all of them wait in the queue. Measured is from the plug's end to the row's end by the kernel's
times of the fences. No timestamps in the command buffers. The pass: clear, one draw of two triangles, nine taps of a picture of the same size, RGBA8, no compression (storage usage). 8x9 and 224x112.
  A  six passes in one submit, none reads another, no barrier           F  B as six compute dispatches with barriers, one submit
  B  as A, each reads the one before, barrier colour output to pixels   G  as D, each submit waits for the fence of the one before (SYNC_FD) at colour output and pixels
  C  as B, barrier from all commands to all, as iDroid's runtime has    H  as G, the submits from two VkDevices in turn
  D  as A, six submits                                                  Z  as G, waiting at every stage
  E  as D, the submits from two VkDevices in turn
  and rows of ONE pass of A, E, F, G: the slope from one to six leaves out what is not the passes'.
Asked for were A to F; G, H and Z were added: in E nothing holds the order of two devices, so the GPU may take three and three; in H it cannot. Z tells whether a wait at the pixels alone lets the vertices run ahead.
ORDER. Nine rounds, each with every arm and size once (26 rows); even rounds go through the list forwards, odd ones backwards. Round 0 is not counted. Arms are compared within a round, so warmth and drift go out.

EVERY SUBMIT, all Vulkan's, none waited for longer than 500 ms, no retry
  2        one a device at the start: layouts and the colour of the pictures read
  to 22    the plug alone, 4 loops, then double, each twice, until the second takes 3 ms from its submit's return (never one used that takes over 10)
  918      9 rounds of 26 plugs, 60 single passes (D, E, G, H, Z at two sizes), 8 rows in one submit (A, B, C, F), 8 rows of one pass
  60       after each row of round 0 and round 8: its pictures copied for the CPU and cleared, one a device
  then a second process, the call logger beside it (fulllog_gfx.so, no memory dumps): 2 at the start, 9 plugs, 34 of rows (every arm once, six passes, 8x9). For its CALLS alone, its times say nothing.
Together at most 1,047, some 10 s. The first picture that is not right ends the program (exit 5), a fence later than 500 ms ends it at once (exit 4).

EXPECTED at 396 MHz, 8x9, us a pass: A slope 130 to 180; B - A 0 to 30; C - B 30 to 100; D - A 0 to 30; E - D and H - G 0 to 50; F slope under 60; G - D 0 to 120; Z - G 0 to 60. 224x112: 60 to 200 more than 8x9 in every arm.
Of the calls: 7 kicks of 130.10 for each row of passes (plug and six), so passes are not joined; two VkDevices make two connections or at least two memory contexts and two render contexts; hCheckFence or
hCheckFence3D is not -1 in G, H and Z, and in B and C it is -1.

THE BARS (read.py; 8x9; a figure needs 5 of 8 rounds, a row counts only if it was sent whole behind the plug and the clock stood)
  H - G            80 and more: the change of address space and context is most of the price: a second set of places in one address space is worth building
                   up to 30: it is not that.   Between: a part of it.   E - D is read the same way, but only if the devices really took turns (4 changes of 5 in the order of the ends)
  A slope          130 and more: a pass has that price for him too, in one address space and one submit; then only fewer passes help
                   up to 80: his is cheap, so ours has something his has not, and the words are to be compared again.   Between: both
  F over A slope   under 0.5: a blur chain as one compute kick is worth a design.   Over 0.8: it is not
  C - B            30 and more: iDroid's barrier costs him that for each pass
  a picture wrong  nothing is learned
  the calls show one memory context for both devices: E and H say nothing about address spaces.   Fewer kicks than passes: A says nothing about a pass's price
NOT SHOWN by it: our own driver; more than one draw or attachment; passes that load; blur programs of iOS's (this one has nine taps of its own); clocks above 396 MHz if the clock stays there; iOS beside it.

RUN (coordinator only, iOS off, the phone locked): sh $PVRSP/vkrows/run.sh     once. It takes the phone's lock, moves PHONE-STOP aside and back, waits for the dark, presses no key beyond pre.sh's wake.
