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

### Loads and stores (memisa batch, 2026-12-17)
129 GLSL compute shaders, each differing from a copy `v[b+800]=v[b]` in one thing (load offset, store offset, number
of loads 1-16, load stride, number of stores 1-8, stored register, uvec2/uvec4, index source, workgroup size,
binding number and count, barrier, 9 operations). Compiled by glslc, compiled and run by the vendor Vulkan driver
(own copy of `comp.c` with 1-4 bindings, 1 workgroup, passive `libdumpsmall.so`); no FAIL. The program was found
through the PDS data words (+0x10 = start >> 2, +0x00 = last word >> 2), at page offset 0x280; where two mappings
matched, the one at 0x3280 was taken (it was the only one with a shader-like start in all checked cases). 127 found;
`idx_global` and `idx_wg` are two-part programs (`f0420050 0dadd001` ... `0da5d001`) and were read at 0x3280 directly.
Raw dumps and `codes.txt` (program bytes): scratchpad `memisa/`, not in the repository.

Memory groups are 4 words and start with byte `4e`. One load or store group moves several elements:

| Field | Bits | Value | Found from | Tested by predicting (byte for byte) |
|---|---|---|---|---|
| count | 73-78 | number of elements (bit 72 always 1) | nld_2-8 | loads of nld_9-16 (count up to 16, bit 77 never seen in training), str_8/64/128/256, 8 op_*, srm_0, srm_7: **21 of 21** |
| words per element | 87-89 | 1-4 (uvec2 = 2, uvec4 = 4; v[b],v[b+1],v[b+2] gave one 3-word load) | vec2, vec4, str_1, str_2 | (in the 21 above only the value 1) |
| byte stride | 98-113 | distance of elements in bytes (1 when count = 1) | str_3, 4, 16 | 32, 256, 512, 1024 and 896 (srm_7: r7 and r0 loaded as v[b+0] + 7*128): in the 21 above |
| f | 42, 43, 44, 50 | same value in the load and the store of a program (3, 5, 6, 7, 8 seen) | nst loads | stores of nst/sts 4-8 from the nst_3 store + count + f of the program's load: **10 of 10** |

- **Failed:** the same store prediction from the nst_2 store: 0 of 12, all only in bit 26 (word 0 bits 25-26 also vary in the nld stores: `0404`/`0406`/`0400`). Unknown field.
- **Extra check, batch 3 (not used to find the fields):** the load reads count 8, stride 128 (r0-r7 = v[b+32k]) and the store count 9, stride 128 (v[b+256] and v[b+288+32k]): both fit the GLSL. Their other bits differ from the templates (load 42, 45, 50, 61; store 45, 52, 53, 55, 59, 60), so dis.py still prints them as unknown.
- **The end group:** the program ends `1c0b0080 1c030080` when the last memory group has bit 8 set, else `1c070080 1c030080`: **126 of 126** programs (nld_12 has no `4e` group: it was compiled to `2a`/`0b` groups).
- **Not in the code:** the load/store offset (offsets 100, 128, 512, 700 and 800, 900 gave identical code: the offsets come from constants prepared outside, small offsets change only the ALU groups that build the address); the binding number (bindings 1, 2, 3 identical to 0); the workgroup size (2-128 identical; 1 removes the index computation); `barrier()` without shared memory (identical code).
- **Several buffers:** with 2 or 3 bindings, bits 44-45 and 114-115 of the memory group are 0, 1, 2 for the first, second, third buffer (bind2_01, bind2_10, bind3). A load with a constant address (`v[3]`) also has 114 = 1. 3 programs; not tested.
- **The register of the stored value:** in the nld stores bits 52-56 take values 2-18 that grow with the number of loads. Not tested (the allocation cannot be predicted from the GLSL).
- **Start group** `4b06a306 00080080` (and `5b`, `7b`, `a2`, `a307`, `02`/`0c` variants): present only when the address uses b with offset 0 and only some programs have it; 56 programs start directly with an ALU group (`f0`, `d0`, `b0`, `a0`), `idx_const` and `wg_1` are just load, store, end. So there is no required start group. Bits 4, 24, 33, 42 count upwards with the number of loads (0 for 1-2, 1 for 3, 2 for 4-6, ... 8 for 16); meaning not known.
- Index source: gl_LocalInvocationID.x gives the same code as gl_LocalInvocationIndex. gl_GlobalInvocationID and gl_WorkGroupID give two-part programs whose first loads read bits 120-121 set (word 3 top byte `83`): probably another memory space; not decoded.
- Operation pairs (one program each, not tested): x op y with loads v[b], v[b+32]: add `404c9810 00229081` (sub is the same plus a third word `980a2c84`), and `78718080`, fadd `5ba68184`, fmul `dd868184`, or `7871e05d 0108b6a5`, xor `7871e05d 01083620 4080009a`, shr `7861e014 4028b6a5`, not `7853e05d 85083620 4080009a`.

`dis.py` prints the two tested forms as `ld`/`st` with count, words, stride (and f); values never seen get `?`. Its self-test
checks 6 vendor memory groups and `asm.ld`/`asm.st` round trips. Share decoded: batch 3 unchanged at 448 of 3360 (13%)
because the batch 3 load/store differ in register bits; memisa programs 250 of 965 (26%).

**Could we write a whole shader now?** Not yet without vendor groups: the address computation (`d04c8638 ...`, `f0..`
ALU groups using constants prepared outside), the register fields of loads and stores, and how the descriptor/constant
registers are filled are not decoded. What we can do: take a vendor shader of the right shape and change the element
count, stride and words of its load/store with `asm.ld`/`asm.st`. Runs that would prove it (need approval for asmrun or
rawcompute): (1) the nld_2 shader with its load changed to count 3-8 / stride 4-1024 and the store kept, checking which words
arrive; (2) the batch 3 shader with the load count lowered to 4 (r4-r7 then keep old values); (3) nst_3 with the store count
lowered to 2, checking that v[b+64] is untouched.

### Loads and stores run on the GPU (2026-12-17, 8 runs, vendor driver submits, only program code ours)
Runner: asmrun.c with a 16 KiB buffer (4096 seeded words, all dumped); scripts and log in the scratchpad `ls/`, not in the repository.
- **Proven:** baseline nld_8 unchanged (sum right, nothing else written); nld_2 load stride 128->256 gives v[960+b]=v[b]+v[b+64];
  nst_3 store count 3->2 writes v[b], v[b+32] and leaves v[b+64] untouched; batch 3 load count 8->4: r0-r3 right, r4-r7 not. 4 of 4 predictions.
- **Failed:** nld_2 load count 2->3 with stride 4 wrote nothing in the buffer. Inferred: the third loaded register overwrote the
  register holding the store address, so the store went elsewhere (no fault or device-lost seen).
- **nld_8 store count 1->16 (bits 52-56 = 10 unchanged):** element 0 = the sum, elements 1-4 = v[b+128..224] (loads 4-7), 5-15 unidentified.
  Inferred: a store of count n reads n consecutive registers, and the load put element k in register (bits 52-56 numbering) 7+k.
- **Store bits 52-56 set to 0 or 7 (count 16): nothing written in the buffer.** So 52-56 is not a plain data-register field, or it
  also affects the address. Treated as possibly address-related; not changed further. Load bits 59-62 not tested.

### Register reads R9-R15 in batch 3 (2026-12-17, 8 runs, `and t = Rn & Rn`, memory groups untouched)
- **Measured:** R1 = v[b] (control). **R9 = 0x0036f000 + 4b** (rises by 4 per invocation: low word of the address of v[b]).
  **R10 = 0x80** and **R11 = 0x400** in all 32 invocations. R12-R15: 32 different values each, none equal to an input word or a
  stored product (unidentified). Products and the rest of the buffer were unchanged in all 8 runs.
- **Inferred:** R9:R10 is the 64-bit address of v[b] (0x80_0036f000 fits the 40-bit GPU addresses seen elsewhere), and R11 is
  the store offset in bytes (v[b+256] = +0x400). So in batch 3 the address registers sit directly after the loaded block
  R1-R8. A load or ALU write that reaches R9-R11 would misdirect a later store.
- **Runs 3, 7, 8 under this model (inferred, not proven):** in memisa nld_2 the loads land just below the address registers
  as well. A third element then overwrites the address-register low word, so the store goes outside the buffer: this fits run 3.
  Run 6 changed only the store count, so it fits too. Runs 7/8 (store bits 52-56 = 0 or 7) are still unexplained by it:
  the address registers were not written there. Store numbering (bits 52-56) and ALU numbering are not yet linked.

### Load bit 61 (batch 3, count 1, 2026-12-17, 8 runs; store, address groups and other load bits untouched)
- **Measured:** control (load count 8->1, bit 61 kept): R1 = v[b], R9 = 0x0036f000+4b (same buffer address as before).
  With bit 61 cleared (field 58-63: 14 -> 6), v[b] = A+8192+4b as input: R1 no longer holds the loaded word, and the word is
  in none of R1-R15 (R1-R8 through the stored products, R9-R15 through `and t`). R9, R10 = 0x80, R11 = 0x400 unchanged; the
  store wrote exactly v[256..543] in all 8 runs.
- **Inferred:** bit 61 changes the load destination, so bits 58-63 (or a part of them) hold the destination. With 14 -> R1, the
  value 6 would be 8 below R1, outside the R1-R15 range the ALU fields can read. That fits but is not proven: the
  register the word went to was not found.

### Load bit 61 with count 9 and 8 (2026-12-17, runs 25-26)
- **Measured:** bit 61 cleared, count 9: R1..R8 = v[b+32k] for k = 1..8 (element k in R_k). Predicted R1 = element 8: **failed**.
  Count 8 (replacement run, predicted from run 25 before running): R1..R7 = elements 1..7, R8 leftover: **held**. Store,
  R9-R11 and the rest of the buffer unchanged in both.
- **Inferred:** with bit 61 cleared the load block starts one register below R1 (call it R0; not readable through the ALU
  fields, where 0 means t; t still held its own value). With bit 61 set it starts at R1. So bit 61 adds 1 to the
  destination register; the field is probably bit 61 and up (not 58-63 with step 1; bits 59-60 are then something else).
  Tested only for the values 6 and 14 of bits 58-63, so it is not put in asm.py/dis.py.

### Register fields of memory groups: offline model after runs 1-26 (inferred unless marked)
- **Load destination (tag 6):** bits 58-60 look like a tag (values 6, 4, 0 seen); with tag 6, bits 61-63 = number of the
  register that gets element 0, in ALU numbering (field 0 = the register ALU field 0 reads; element k goes to C+k, words of
  an element consecutive). Measured on the GPU only for C = 1 (batch 3) and C = 0 (runs 25/26). Checked against the
  captures: the decoded 12-byte consumers read exactly R0,R1 after a count-2 load with C = 0 in op_sub, srm_0, srm_7 (3 of 3,
  not used to derive it); the 8-byte adds of nld_2-16 read b = 1..n-1 in order, and str_2 (one 3-word element) reads R2
  (consistent, but the 8-byte b field is itself inferred). Weakness: every checked case has C = 0; C = 3 (nld_1, idx_*,
  bind_n, wg_n) has no decoded consumer. Tag 4 and 0 (75 loads) not understood; srm_1-6 and op2_sub (tag 4, C = 0) are
  consistent with the same rule. Not put in dis.py/asm.py.
- **Address register:** F = bits 42, 43, 44, 45, 50 with weights 1, 2, 4, 8, 16 (the old "f" plus bit 45). Batch 3 has F = 9
  and R9 holds the address of v[b] (measured, runs 9-16). In the memisa programs that compute the address with an ALU group,
  F (16, or 3/5/6/7 in nst_3/5/6/7, right after the stored block) never overlaps a tag-6 data block: 71 of 71 groups. In
  programs without an address group (idx_const, idx_const2, wg_1, bind*, vec*) F is 0, 4, 8 = binding 0, 1, 2: probably
  another register class (buffer addresses prepared outside), the old "bits 44-45 = binding" reading.
- **Runs 3, 7, 8 under this model:** nld_2 has F = 16, so a count-3 load (R0-R2) cannot hit the address: run 3 is NOT explained
  by a clobber; the stride-4 multi-element load may be an invalid form. Runs 7/8 (store bits 52-56 = 0 or 7) are not
  explained. Run 6 fits.
- **Store source:** not solved. Bits 52-56 (with 50-51) hold a value in stores whose data comes from ALU results (nld_n:
  2,2,3,6,7,10,11,14,15,18, always 2 or 3 mod 4; batch 3: 11), tag 6 + bits 61-63 = 0 in stores of loaded/R0-based blocks
  (nst_n). Run 6 gives store value 10+k = register k+3 for k = 1..4 if the loads are in R4-R7, which does not fit batch 3
  (value 11 reads t first, and R4 is not t). So the 52-56 numbering is not the ALU numbering plus a constant.
- **Missing for our own load + ALU + store:** the store-source field, ALU destinations other than t/D, the meaning of tags
  4/0, and how the address register F is filled (the `c04c8e38`/`d04c8638` group and constants from outside).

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

## Fragment and background programs (rawtri render, offline, 2026-12-17)
Details and evidence: GFX-NOTES.md "Our own fragment code". Nothing below is in dis.py/asm.py.
- **[meas]** A program can end with a lone `1c0b0080` (the fragment program at 0xe000249680; no `1c030080` after it).
- **[meas]** The fragment groups `23cf0604 00084080`, `238f2604 00084000 00050080`, `03ce2204 00084080`, `038e8206 00084000 00050080`
  and the background group `0b8e8204 00084080` differ in word 0 only in bits 3, 5, 8, 14, 18, 21, 23, 25.
- **[inf, 5 groups, post hoc]** bits 14, 21, 25 (weights 1, 2, 4) = source shared register: 1-4 in the fragment groups (colour
  DMA'd to ao 1-4), 0 in the background group (clear word at ao 0). Patches p1-p3 in GFX-NOTES test it.
- **Update (12 vendor variants, GFX-NOTES "Fragment variant captures"):** the source field is confirmed by held-out prediction:
  from the base program it predicted the f01/f02/f03 programs exactly (6 of 6 changed words). In dis.py as `fcvt` (unorm8 output
  conversion group, source sh S); the output byte follows the group, not a decoded field.
