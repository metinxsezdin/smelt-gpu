# Own programs with an ALU destination register (offline, 2026-12-17, nothing run)

`pvr/tools/aluown.py OUTDIR` writes 10 programs (NAME.bin 256 bytes, NAME.txt 1024 expected words, NAME.alt) for
`rawcompute --submit 0xffffff NAME.bin NAME.txt`, and checks them offline. Output used: scratchpad `aluown/` (not in the repo).
New in `asm.py`: `alu(name, a, b, d, neg, extra)` (sub/mul/add with destination d, bits 19, 41, 53, 59), `st_data`, `build_st`
(store bits 25-26 only; 52-56 never touched), `setbits`. `alu("add", 0, 1, 3, extra=(45,))` equals the vendor op_add group byte for byte.

Shell: batch 3 (sub_3_4) as in mkraw.py; load, address, store and the 8 in-place multiplies unchanged. Every program first writes
t = R2 - R3 (so t is known and a result that lands in t is visible); a result in R_d shows up in product slot d-1 (v[288+32(d-1)+b]).
rawcompute prints only the right-word count and the first wrong word, so each .alt file gives that line under every hypothesis.

| Program | Change vs previous | Main prediction | Separated alternatives (first wrong / count) |
|---|---|---|---|
| p01_sub_d7 | sub R7 = R4-R5 | 1024; slot 6 = (r3-r4)*(0x1001+204) | to t: v[256], 960; lost/D: v[480], 992; R6: v[448]; R8: v[480], 960 |
| p02_mul_d7 | sub -> mul | slot 6 = r3*r4*c6 | to t: v[256]; lost: v[480] |
| p03_add_d7 | mul -> add (8 bytes, inferred) | slot 6 = (r3+r4)*c6 | a-b / b-a / lost: v[480] with distinct values; to t: v[256] |
| p04_mad_d7 | R7=R4*R5; t spacer; R7=R7+R6; bit 45 on all | slot 6 = (r3*r4+r5)*c6 | mul lost or stale read, add lost, add as sub: v[480], distinct values |
| p05_st1 | p01 + store data 1 | v[256+32j+b] = R(1+j): products shifted, v[512+b] = R9 = 0x36f000+4b | ignored: v[256]=t; nothing written: unchanged_t=1; units 2/4: other values |
| p06_st2 | data 2 | ..., v[480+b] = R9, v[512+b] = R10 = 0x80 | as p05 |
| p07_st3 | data 3 | ..., v[448]=R9, v[480]=0x80, v[512]=R11=0x400 | as p05 |
| p08_sub_d6 | p01 without bit 19 | slot 5 | bit 19 weight 2: v[416]; weight 4: v[352]; lost: v[448], 992 |
| p09_sub_d5 | p01 without bit 41 | slot 4 | weight 1: v[416], 960; weight 4: v[352]; lost: v[416], 992 |
| p10_sub_d8 | bit 59 alone | slot 7 | ignored -> t: v[256]; lost: v[512]; lands in R7: v[480] |

Offline checks (all 10 OK): code 176-200 bytes (runs worked at 160-216), group split covers the code, end groups `1c0b0080 1c030080`,
load identical to the base, store differs only in bits 25-26, every own group equals a known sub/mul/add form, count 9 / stride 128
store unchanged so writes stay in v[256..543] of the 1024-word buffer; every pair of hypotheses gives a different result line.
Assumed, not shown: R9-R11 hold the same values under rawcompute as under asmrun (same buffer VA 0x800036f000); a spacer of one or
more groups is enough between a register write and its read (p01-p03, p05-p10 have >= 5 groups; p04 relies on bit 45 + one spacer).

## After ALU batch 4 (2026-12-17)
p03 now sets bit 45: the group form equals the vendor's 8-byte adds (11 of 11, `ISA-ALU-NOTES.md` batch 4). p06 and p07 are put off:
their stored block reaches R9-R11, where the vendor also changes the start group and store bits 52-56. Run order: p01, p02, p03, p08,
p09, p10, p04, p05 (8 runs).

## Runs on the phone (2026-12-17, iOS off) [meas]
p01, p02, p03, p08, p09, p10, p04, p05, one run each: **8 of 8**, all 1024 words equal to the main prediction, no fault.
So, as our own code: destination bits 19, 41, 53, 59 have weights 1, 2, 4, 8 (R5, R6, R7, R8 written); 8-byte add; mul and sub into a
register; mul, one spacer group, add (a*b+c) with bit 45; store data register 1 (bit 25). Not run: p06, p07, the one-group mad.
