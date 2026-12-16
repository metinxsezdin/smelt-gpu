# PowerVR D-Series USC instruction notes (Pixel 10 Pro)

State on 2026-12-17. Worked offline from the captures in this folder (batches 1-3), the vendor-compiled chains
(`gen5.py` output) and the vendor buffers saved by `vadump.c` (not in the repository). Nothing here was run on the
phone unless it says so. Bits are numbered from bit 0 of the first byte of a group, little endian.

Tool: `pvr/tools/dis.py` (disassembler). `python3 dis.py --test` checks it; `python3 dis.py -f FILE [OFF [LEN]]`
or `python3 dis.py HEX...` prints groups. A group is shown as decoded only when every bit outside its known fields
equals the pattern; anything else is printed as `unknown` with its raw words. Its "closest" note only lists the
bits that differ from the nearest known pattern. That is a comparison, not a decode.

## Measured

### Groups and programs
- 32-bit little-endian words. Bit 31 set ends a group. Groups have 1 to 4 words (HANDOVER, batch 3).
- The last group of a program is `1c070080` or `1c030080`. `1c0b0080` was seen only directly before `1c030080`.
- **New: the PDS heap points to program starts.** The USC code heap at 0xe000210000 splits into 30 programs when it
  is cut after each end group. 26 of the 30 starts appear as `(address >> 2)`, low 32 bits, in the PDS heap
  (0xda00010000), each once, at word 2 of a PDS block. So cutting at end groups finds real program starts, and
  PDS code holds USC addresses as address/4. The other 4 programs (offsets 0x0-0x12c) are not referenced there.

### Register operations (batch 3, plus programs run on the phone)
Register field value n: 1-8 = R1-R8 (r0-r7 in the batch 3 shader), 0 = t. Second field 0 plus bits 7 and 24 = D.

| Pattern | Size | First field | Second field | Other known bits | Support |
|---|---|---|---|---|---|
| shl | 8 | 25, 36, 44, 47 | 13, 17, 34, 29 | - | 56 programs, own runs |
| and | 8 | 25, 36, 44, 47 | 13, 17, 34, 29 | - | 50 programs, own runs |
| and, short | 4 | 25 | 13, 17, (none), 29 | - | 6 programs (3 pairs) |
| mul | 12 | 42, 61, 57 | 6, 16, 17, 36 | 7+24 read D, 45 | 56 programs, own runs |
| sub | 12 | 15, 38, 37 | 6, 16, 17, 36 | 84/85 negate, 4+9+43 write D, 7+24 read D, 45 | 56 programs, own runs |

- **New: the 4-byte `and`** is the 8-byte form without bits 34, 36, 44, 47. Fields found from `and_0_1` only; they
  predict `and_0_2` and `and_0_7` (and their swapped twins) exactly: 4 of 4. It also explains why only these three
  pairs use the short form: they are the only pairs whose register numbers (1 with 2, 3 or 8) need none of the
  missing bits. No pair that fits the short form used the long one.

### Constants (batch 1 and 2)
- **Constant shifts:** shl and shr by N use the shl/shr pattern with a 7-bit selector at bits 13, 17, 29, 34, 35,
  39, 48 (29 amounts; table in `dis.py`). It contains the second register field. Test: built from shl, it predicts
  shr for all 29 amounts (HANDOVER batch 2). **New test:** x*2, 4, 8, 16, 32, 64, 128 (batch 2, not used to build
  the table) disassemble as shl #1 ... #7: 7 of 7. Failures: amounts 0, 20, 25 and all 32 asr use other forms.
- The batch 2 constant shl differs from the batch 3 register shl only in bits 9, 11, 15, 16, 37 (all 29 amounts the
  same) besides the selector. Same bits for and-with-constant against the batch 3 `and`. What they are: not known.
- **New: 8-byte add with a constant.** Bits 6, 16, 17, 36, 48 vary, and nothing else (9 programs plus x-1).
  These are the second source field of sub/mul (6, 16, 17, 36) plus bit 48. Each constant has its own value:
  1, 2, 3, 4, 7, 8, 16, 24, 255, and -1 (from x-1). Support: one program per constant. **Not tested** on unseen
  programs: there are none in the data.
- **Failed:** the shift table does not carry over to `and` with a constant. For x & K, the same 7 bits match the
  shift table for K = 5 only (1 of 9). Nor does it carry over to add: best agreement of any add bit with any shift
  bit is 7 of 8 constants. So constants are not one shared table indexed the same way in every operation; or the
  selector bits mean different things per operation. Not separated.
- x+K for other K takes 12 or 16 bytes; 94 constants share one 8-byte group that reads the constant block.

### Pairs from batch 1 (one program each, so support is 1 and nothing is tested)
| Pair | Result |
|---|---|
| fmin / fmax | differ in bit 40 only |
| fadd / fmin | differ in bits 9, 44 (and 40 for fmax) |
| fadd / fmul | many bits; no single field |
| imax / umax | bits 10, 11, 23 |
| and / or | 7 bits in word 0, bit 32 |
| or / xor | xor is 12 bytes; first 8 bytes nearly equal to or |
| popc / msb | bit 93 only |
| add / sub(x-y), shrv / asrv, mul / mad2 | identical code (the compiler made the same program) |
| sub / rsub | rsub is the 12-byte sub form, sub an 8-byte form |

### Vendor dependent chains (gen5 dumps: sub2, sub3, s2*, s3*, chain4, mulsub5, tree, shl4)
- The first sub of each sub chain decodes fully: write D, bit 45 set. 8 programs (sub2, sub3, s2a, s2c, s2d, s2e, s3a, s3c).
- Groups that read D after it differ from our sub pattern in bits 18+29+40 (6 programs, always the three
  together), 39+40 (2), 40 alone (chain4's first sub, which writes D and does not read it), 19 (tree).
  Bit 40 is in all of them. On the phone (HANDOVER): with 7+24 set, 18, 29 and 45 extra still worked, 40 did not.
  No rule found that predicts which set appears: the guess "18+29+40 = last op writing t" fails on sub3
  (middle op has it too, last op has 39+40).
- tree has a sub with only bit 4 of the destination bits set (4, 9, 43 = 001): never run.

### Share of groups decoded by dis.py
| Data | Groups | Decoded | Operations under test decoded |
|---|---|---|---|
| batch 1 (63 shaders) | 770 | 148 (19%) | 25 of 63 (constant shl/shr, small add) |
| batch 2 (391) | 4687 | 857 (18%) | 75 of 391 (58 shifts, 9 adds, 7 mul by 2^n, x-1) |
| batch 3 (224) | 3360 | 448 (13%) | 224 of 224 |
| USC heap 0xe000210000 | 476 | 30 (6%) | only the end groups |

Most undecoded groups are common prologue/epilogue groups (`4e..` 3-4 words, `f0..`, `1c..`) and the batch 3
multiplies by a constant (`202c13..`, `602c1b..`), which are 1-3 bits from the mul pattern.

## The USC code heap at 0xe000210000 (vendor code, not copied here)
Used part: 0x0-0x6a00 of 0x2a000 bytes, 5 blocks, 30 programs, 476 groups, all ending on a group end.

| Offsets | Count | Bytes | Shape | PDS reference |
|---|---|---|---|---|
| 0x0, 0x64, 0xc8, 0x12c | 4 | 100 each | 11 groups, mostly `ca` (float-like) groups, end `1c070080` | none |
| 0x200, 0x280 | 2 | 16 | one 3-word `aa` group + `1c030080` | PDS 0x0, 0x180 |
| 0x210, 0x290 | 2 | 48 | `5c`, `aa`, `1c` groups | PDS 0x80, 0x200 |
| 0x240, 0x2c0 | 2 | 64 | `aa`, `1c`, `5c` groups | PDS 0x100, 0x280 |
| 0x300 and 9 copies | 10 | 224 | 22 groups, `4e`, `f0`, `78`, `1c` | one PDS block each |
| 0x4c0 and 9 copies | 10 | 180 | 18 groups, same kinds | one PDS block each |

The 224-byte and 180-byte programs repeat byte for byte at 0x2300, 0x4300 and 0x6300 (several per block). None of
their non-end groups decode.

**Which one the fill uses (inferred, not measured):**
1. PDS 0x0 -> USC 0x200 or PDS 0x80 -> USC 0x210. Reasons: the control stream has two words ending in 0x...000
   and 0x...080 (+0x44 and +0x38), the offsets of these two PDS blocks; a fill needs very little shader code, and
   0x200 is the smallest program (one group). These are the first programs the driver put in the heap.
   Against it: HANDOVER reads the 0x80 at +0x38 as probably address bits 32-39; both readings are guesses.
2. The 0x0-0x12c programs: not reached from the PDS heap, so they are probably used by something else (firmware or
   another path). Weak reason only.
3. The repeated 224/180-byte programs look like per-context copies of a larger shader; less likely for a fill.

## Open points and phone experiments that would settle them
1. **Which program the fill runs:** fill with the USC heap copied but one program at a time replaced by a
   copy of `1c030080` (or the PDS word pointing at it changed to another program); the one that stops the write is it.
   Same for the PDS heap blocks at 0x0, 0x80, 0x180.
2. **The control stream words +0x38/+0x44:** change the low byte (0x80 <-> 0x00) and see whether the fill changes.
3. **Constant selector of add (6, 16, 17, 36, 48):** run x + K with the 32 possible values in our own program and read
   which constant each gives. That gives the table and shows whether it is a register bank.
4. **Bits 9, 11, 15, 16, 37 of shl/and:** run our register shl with them set, one at a time.
5. **Vendor bits 18, 29, 39, 40:** run sub chains reading D with each subset, as in `test_dst4.py`, but also with
   bit 40 on the group that writes D (chain4 case).
6. **Destination bits 4, 9, 43 one at a time** (tree has 001): where the result goes.
7. **fmin/fmax bit 40, popc/msb bit 93:** flip the bit in our program and compare results.
8. **The 4-byte and:** run it with our own registers (R1 with R2, R3, R8) to confirm the short form decodes the same.
