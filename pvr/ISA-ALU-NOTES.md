# ALU destination, store source, and a first mini compiler (offline, 2026-12-17)

Everything here comes from captures that already existed: batch 3 (224 programs, `isa_codes3.txt.gz`, dumps in `out3/`),
memisa (127 programs, scratchpad `memisa/`) and batch 1. Nothing was run on the phone. Bit numbering is the same as in
ISA-NOTES.md (bit 0 = bit 0 of the first byte of the group). [meas] = read directly from vendor code, [test] = predicted
on held-out data before looking, [inf] = inferred, not tested.

Scripts (all in `pvr/tools`): `alu_lib.py` (finder port, field names, field search), `alu_old.py` (all tests below),
`alu_gen.py` (next batch), `alu_capture.sh` (phone capture, not run), `alu_ana.py` (analysis of the next batch).

## Results

| Field | Bits (weight 1, 2, 4, ...) | Held-out result |
|---|---|---|
| ALU destination, 8-/12-byte integer groups (add, sub, mul; byte 1 `4c`/`2c`) | 19, 41, 53, (59) | **byte for byte: 2 of 2** (products k = 5, 6); field value only: **20 of 20** distinct memisa groups |
| mul first source, 4th bit | 74 = weight 8 | none (one sample, k = 7) |
| store data register (first element) | 25, 26 (higher bits never non-zero) | field value only: **35 of 35** distinct (group, store) pairs; plus GPU run 6 below |
| store "S" register (bit 53 set) | 52, 54, 55, 56 = start group bits 4, 24, 33, 42 | **post-hoc fit, not held out** (first try with bit 50 instead of 42: 9 of 19) |
| address group dst = F of the memory groups | - | **failed: 12 of 45** |

Only the product test is byte for byte. The others compare the value of one field.

### 1. Destination of the batch 3 multiplies [meas] [test]
The 8 products `r_k * (0x1001 + 34k)` of batch 3, for k = 1..7, differ from the register `mul` template only in:
- bits 19, 41, 53, 59 = **k+1** (weights 1, 2, 4, 8),
- the first source field 42, 61, 57 (+ bit 74 as weight 8) = **k+1**,
- the second source field 6, 16, 17, 36 = **k+5** (the constants sit in consecutive slots 6..12),
- bit 28 = 0 (1 in every register mul): probably "second source is a constant", not tested.

The products are computed in place (destination = first source = R_{k+1}), which fits the store: it reads t, R1..R8
in that order (t = register 0, measured). The products alone cannot tell the destination from the first source.
The 56 register muls of batch 3 can: their first source runs over 1..8 while 19/41/53/59 stay 0 (they write t). With
them in the fit, `find_fields` gives dst = [19, 41, 53] and a = [42, 61, 57] with no overlap.
**Held-out (byte for byte, all 12 bytes):** trained on k = 1..4 plus the 56 register muls, predicted k = 5 and 6: **2 of 2**.
k = 7 cannot be predicted (bits 59 and 74 are never set in training). k = 0 (`602c5810 ...`) is another form and is not used.

### 2. The same destination field in the memisa adds [test]
The 8-byte add `404c9810 00229081` is the first 8 bytes of the 12-byte sub (`... 980a2c84`) with the end bit set, so the
fields of sub carry over: a = 15, 38, 37; b = 6, 16, 17, 36; dst = 19, 41, 53. Checked as follows:
- `nst_8` (`x+0 .. x+7` stored as one block): the seven add groups write dst 1, 2, ..., 7 in order (bit 53 for 4-7).
- `alu_ana.py --memisa`: dst field found from nld_2..8, op_add and nst_8 (14 distinct groups); predicts the dst of the 20
  other distinct groups (nld_9..16, nst_2..7, str_2, op_sub, op2_add, op2_sub, srm_0, srm_1, bind3): **20 of 20**.
  (The first run said 18 of 20: the test harness had picked the address group instead of the multiply in srm_0/srm_1;
  fixed in the selection, no bit changed.)
- The intermediate adds of the nld chains (`504e..`, `304e..`, `704e..`) have bit 4 and bit 9 set and dst field 0: they
  write D (ISA-NOTES: D = bits 4, 9, 43). The last add reads D (bits 29/30 differ; not separated).

### 3. Store data register [test]
**Bits 25, 26 of the store = register of the first stored element** (low two bits; the higher bits were never non-zero).
Found from nld_2, nld_3, op_add. Test (`alu_old.py`): the field equals the dst of the ALU group that computes the first
stored value (nld, str, srm, op/op2 add/sub, bind3, nst: dst of last add minus n-1), or the load register C (bits 61-63)
for copies (ldo, sto, src, idx, wg, bind, vec). **35 of 35** distinct (group, store) pairs. The first run gave 33 of 35:
nld_1 and nst_1 had been labelled "ALU" although their GLSL is a plain copy (`x+0` folds); relabelled from the GLSL, no bit
changed. This also explains the old "unknown field" at word 0 bits 25-26 (`0404/0406/0400`) in ISA-NOTES.

**Confirmed by a GPU run not used in the fit:** ISA-NOTES run 6 (nld_8, store count 1 -> 16) gave element 0 = the sum,
elements 1-4 = loads 4-7. nld_8's store data field is 3 and its loads sit in registers 0-7 (C = 0), so elements 1-4 are
registers 4-7 = loads 4-7, as measured. (Runs 25/26 "R0 below R1, t kept its value" are not re-examined here.)

### 4. The 52-56 value of stores [post hoc]
In stores with bit 53 set, bits 52, 54, 55, 56 equal bits 4, 24, 33, 42 of the start group `4b06a306 ...` of the same
program, in all 15 distinct pairs including batch 3 (value 5; raw 52-56 = 11). This is a fit, not a prediction: the
mapping was read off a table of all programs, and the first scripted test (with bit 50 as weight 8) gave 9 of 19.
This is the value runs 7/8 changed (nothing written), so it is not the data register: [inf] it is an address/offset
register that the start group fills (in batch 3 the old reading "R11 = store offset 0x400" has raw value 11). Stores
with bit 53 clear (nst/sts) have 0 there.

### 5. Failed / open
- **Address register:** the hypothesis "the ALU group before the first load writes dst = F (bits 42-45, 50) of the
  memory groups" was seen on nst_3/5/6/7 and fails on the held-out set: **12 of 45**. All failures but two are
  `d04c8638 ...` groups with dst field 0 and F = 16; they differ from `c04c8e38` (F = 3) in bit 4. [inf, post hoc]
  bit 4 may be a 5th destination bit (weight 16), which would also make D (bits 4, 9, 43) an ordinary high register. Untested,
  and it conflicts with the next point: nld_2 has F = 16 but T = 4, so at most one of "bit 4 = 16" and "T = register count"
  is a plain register number.
- **Register count:** PDS data word +0x14 (next to the program pointer) is 4, 8, 12, 16, 20 for nld_2..16, 12 for batch 3,
  0/2 for small programs: [inf] the number of registers the program uses, rounded up to 4 (or 2). Needed by a compiler.
- **Constants:** the batch 3 constants 0x1023..0x10ef are not in any dumped map as 32-bit words (0x1001 and two others
  only as 16-bit fragments). So the constant slots 6-12 are filled from somewhere not in the dump (PDS immediates or a
  buffer written later). `alu_ana.py` repeats the search for the iaddk constants of the new batch.
- **Floats:** fadd/fmul/fmad exist only as 1-2 programs each, in different shells (op: `5ba68184`, `dd868184`;
  op2: `7f2e8004 000a4080`, `ff0e8004 08024080`; batch 1 fmad `3b46c80c 00024080`). Nothing can be decoded from that.
- **Integer add with a register as dst > 7, sources > 7, D reads in 8-byte adds, constants other than batch 2's**: open.
- The 4-byte logic/float groups (`78..`, `5b..`, `dd..`) do not use these fields.

## Next capture batch (alu_gen.py, 150 shaders, not run)
Shell: `r_k = v[b+32k]` (k = 0..7), `v[b+256+32k] = o_k`, with `o_k = r_k` except one output `o_m` = the expression
under test. Expected code: one count-8 load (or two: `r_m` is dead, so the vendor loads 7 values), the op group(s), one
count-8 store. The store fixes the register of every output: dst = register of store element m, sources = registers
of store elements i, j, k (stored unchanged). m and the sources vary independently. Folding is impossible (all inputs
come from the buffer, nothing is shared between outputs); statement order does not matter (SSA).
Checks in `alu_gen.py` (0 failures on 2026-12-17): `spirv-val`; opcode count outside the index arithmetic (the intended
operation is there and nothing else; loads = live inputs); and a row check: for every family fitted on its own, each bit
of dst/a/b/c varies over the training rows and no two such bits are equal or complementary (rows found by a seeded search).
Small families take the register fields from a parent family and only add what is new (alu_ana.py).

| Family | n (held out) | Settles |
|---|---|---|
| iadd `ri+rj` | 12 (3) | add fields |
| fadd, fmul | 12 + 12 (3 + 3) | float dst/src |
| fma `fma(a,b,c)` | 10 (3) | 3-source float group |
| fmac `a*b+c` compiled with glslc -O0 (parent fma) | 4 (1) | glslc -O already emits Fma; with -O0 the SPIR-V has mul+add: does the vendor contract? |
| fmap `precise a*b+c` (parent fma) | 4 (1) | NoContraction: separate mul and add |
| imad `ri*rj+rk` | 10 (3) | the integer a*b+c path |
| isub, imul (parent iadd) | 4 + 4 (1 + 1) | controls: fields known |
| fnadd, faadd, fneg, fabs (parent fadd), fnmul (parent fmul), ineg (parent iadd) | 4, 4, 4, 4, 2, 3 | negate/abs modifiers |
| iaddk `ri+K` (K = batch 2 values + 5, 1000, 0x12345678), fmulk, faddk | 12, 8, 4 | constant slots; compare with batch 2 table |
| u2f, i2f, f2u, f2i (parent fadd) | 3 each | conversions |
| iadd16, fmul16: 16-element shell, m and sources up to 15 | 6 + 6 (2 + 2) | dst bit 59 and source weight-8 bits |
| mov: rotations 1, 3, 4, reverse, swap, all r0 | 6 | moves / store source without arithmetic (vendor may reorder loads instead) |
| dup `d = ri+rj` stored in two slots | 2 | forces a move (or a recomputation) |
| base | 1 | groups common to all shaders |

**What it cannot settle:** every store starts at register 0, so the store data bits above 26 stay unknown; registers
above 15 are not reached.

`alu_ana.py DUMPS SPEC` fits the fields per family on the training shaders, tries base high parts 0-3 for the store
register and keeps the one with fewest unexplained bits, and predicts every held-out op group byte for byte (a group bit
claimed by two quantities with different values counts as wrong). Tested without captures: `--synthetic` (fake programs
from the known add fields plus an invented 3-source form): 7 of 7; `--memisa`: finder 127 of 127 equal to `codes.txt`,
dst 20 of 20. Capture: `sh pvr/tools/alu_capture.sh` (own phone directory /data/local/tmp/pvralu, libikernel check before
the batch and before each run, directory removed at the end also on error, dumps to the scratchpad `alu/`), 150 runs of `comp`.

## Batch 4: the 150 ALU captures (alu_gen.py shell), analysed offline 2026-12-17
Tags in this section: [meas] read from vendor code, [fit] rule found on data that includes what it explains (no test),
[test] predicted on held-out shaders with a rule fixed before looking at them, [guess] not supported by a count.
Programs: 150 of 150 found. Scripts: `alu_ana.py` (pre-registered, unchanged), `alu_ana2.py` (post-hoc fixes, below).

### Honest score: the pre-registered tool, run first and unchanged
`python3 pvr/tools/alu_ana.py SP/alu/out SP/alu/spv/spec.json` -> **TOTAL held-out right 17 of 39**. This is the
recorded score, and it is worth nothing: **all 17 RIGHT are the end group `1c0b0080` compared with itself**. The tool takes
the last non-memory group not in `base`; in every shell where the store is followed by `1c0b0080` (base has no such group)
that is the end group, not the op. Real ALU groups predicted right by the pre-registered method: **0 of 39**.

### Where the method's assumptions fail (fixed in alu_ana2.py, all post hoc)
- F1 op group: take the last non-memory group between the last load and the final store, never `1c..0080`. [meas]
- F2 commutative sources: the vendor puts the smaller register in the first source field and the larger in the second,
  in every iadd/iadd16/imul/imad/isub group of the batch (checked by eye on the dumps and by the fits) [meas]. For sub the subtrahend is marked by
  a negate bit instead (below).
- F3 group form depends on the shell, and the shell depends on m (r_m is dead, so the vendor splits the loads around it):
  the same add is 8 bytes in one shell and 12 in another, a float op is 4, 8 or 12 bytes. Template = training group of the
  same length and same memory groups. [meas]
- F4 fit per name on the rows that have it (alu_ana.py dropped b for families mixing iaddk/iadd).
- Two shell flags in every integer form [fit, held-out shaders included in the count, so not a test]:
  **bit 18 = 1 iff the final store is `4e84...` (program ends with the store, no trailing `1c0b0080`)**: 51 of 51.
  **bit 87 (12-byte forms) = 1 iff the first load is `4ec1...`** (address group before both loads): 30 of 31 (iadd16_13_9_0
  is the exception). Probably wait/dependency flags; meaning [guess].

### Held-out results per family (right/total, byte for byte, the op group only)
| Family | alu_ana.py (honest) | alu_ana2 fit only | alu_ana2 `--rules` | `--rules --flags` (post hoc) |
|---|---|---|---|---|
| iadd | 2/3 (both = end group) | 1/3 | **3/3** | 3/3 |
| iadd16 | 1/2 (end group) | 0/2 | **1/2** (other: bit 87 only) | 1/2 |
| isub | 1/1 (end group) | 0/1 | 0/1 (bit 87 only) | 1/1 |
| imul | 0/1 | 0/1 | **1/1** | 1/1 |
| imad | 0/3 | 2/3 | 2/3 (other: bits 18, 87) | 3/3 |
| ineg | 1/1 (end group) | 0/1 | 0/1 | 0/1 |
| iaddk | 2/3 (end group) | 0/3 | 0/3 | 0/3 |
| fadd, fmul, fma, fmac, fmap, fnadd, faadd, fneg, fabs, fnmul | 7/17 (all end group) | 0/17 | 0/17 (`--pool`: faadd 1/1) | 0/17 |
| fmulk, faddk | 2/4 (end group) | 0/4 | 0/4 | 0/4 |
| fmul16 | 1/2 (end group) | 0/2 | 0/2 | 0/2 |
| u2f, i2f, f2u, f2i | 0/4 | 0/4 | 0/4 | 0/4 |
| **total** | **17/39 (0 real)** | 3/39 | **7/39** | 9/39 |

`--rules` = the integer fields as written in this file BEFORE the batch (dst 19, 41, 53, 59; add a 15, 38, 37; b 6, 16, 17,
36; mul a 42, 61, 57) plus two things fitted on this batch's training shaders: add a weight 8 = bit 40 (from iadd16_2_13_10)
and imad c = 15, 38, 37. With F1-F3 being post hoc, the integer held-out numbers in that column are the cleanest test here:
**iadd 3/3, iadd16 1/2, imul 1/1, imad 2/3, isub 0/1, every miss is only bit 18 or 87.** Fit consistency over all 51 integer
op groups: dst = 19, 41, 53, 59 matches m in 50 of 51 (the miss is imad_1365, where the op is followed by 6 moves and F1
picks the wrong group).

### Integer encodings, compared with asm.py (aluown)
`asm.alu("add", a, b, d, extra=(45,))` (the 8-byte add **inferred** from the 12-byte sub) equals the vendor 8-byte iadd
**byte for byte in 11 of 11 vendor groups** (iadd, iadd16; d up to 14, b up to 12), once bit 18 is set by the shell rule
(3 groups) [meas]. So the inferred add is now measured as a vendor encoding (still never run as our own code). Vendor adds
here always have bit 45. `asm.alu("sub", a, b, d, 2, (45,))` = vendor isub_623 byte for byte; `asm.alu("mul", ...)` =
vendor imul in 4 of 4 up to bits 18/87 [meas].
- dst weight 8 = bit 59 [meas]: dst 9, 11, 13, 14 (iadd16) all use it.
- second source weight 8 = bit 36 [meas] (b = 9, 11, 12, 13, 15). First source of add weight 8 = bit 40 [fit, 2 groups].
- sub: sources sorted like add, **bit 84 = negate the first-source field, bit 85 = negate the second** (isub_320 r2-r0:
  a field = r0 with 84; the other three: 85) [fit, 4 of 4].
- imad `a*b+c` = ONE 12-byte group: mul fields for a, b (sorted), c in 15, 38, 37, and bits 5, 13, 14, 23, 35 differ from
  mul [fit 6 training, held-out 2/3 (3/3 with the flag rule)]. ineg differs from sub in the same bits 5, 13, 14, 23, 35
  plus source bits: not separated (open).
- iaddk (small constants 1..255): bit 27 = 1 and bit 7 = 1, the "b" field then holds an index that is not K
  (K -> b: 1->1, 2->13, 3->2, 4->13, 7->11, 8->14, 16->7, 24->0, 255->2, with bit 48 also varying) [meas]; the mapping is
  not decoded (two values with b = 13 differ in bit 48). K = 1000 and 0x12345678: bit 27 = 0, **bit 28 = 0** (as in the
  batch 3 constant muls) and b = 7 / 6: a constant-register bank.
- **Where the constants are:** 1000 and 0x12345678 occur in none of the 17 dumped maps of their shaders, not as 32-bit
  words and not as either 16-bit half (alu_ana2 search, done by hand; the same for float 0.1 = 0x3dcccccd) [meas]. Like
  batch 3, the constant bank is filled from memory that dumpsmall does not capture. Not settled.

### Floats, conversions, moves [fit, held-out 0]
Float add/mul/fma come in 4-, 8- and 12-byte forms (`4b/5b/0b/1b..` add, `cd/dd/8d/9d..` mul, `49/59/09/19..` fma); per
form there are 1-5 training groups, too few to separate fields: the fits give dst weight 1, 2, 4 = bits 4, 16, 24 in the
8/12-byte forms (fmul16 adds 19 or 33 for weight 8, not separated); sources not separated. Nothing here is fit to encode.
- Contraction: **`a*b+c` compiled without `precise` (glslc -O0, fmac) gives the same group as `fma()`** in 3 of 3 training
  shaders (identical hex); `precise` (fmap) gives a separate mul then add [meas].
- fneg / fnadd / fmulk(-1.0): bit 44 set against the plain form (`08085080` vs `08084080`); fnmul / faddk(-2.0): bit 47
  (`08884080`); fmulk(-1.0) compiles to the fneg group.
  **Correction (2026-12-17, FLT-NOTES 5):** these bit numbers read the printed hex as a big-endian number. In the
  little-endian (gint) numbering used everywhere else, the fnadd negates "44 / 55" are **bit 52 (negate C) and bit 47
  (negate A)**: FLT-NOTES 5.1/5.2 measured fnadd_320 = 47 and fnadd_457 = 52 on batch 5, and the fragment encoder
  (compiler/src/backend.rs, negate 47 = A, 52 = C) re-encodes 95/95 captured float groups with them. The same byte swap
  maps the "47" given here for fnmul / faddk(-2.0) to bit 55; that one was not re-measured, treat it as open. fabs/faadd use a 12-byte form whose third word is `40040080` or
  `50040080` (bit 70, plus 68) [meas]; not separated.
- Conversions u2f/i2f/f2u/f2i: one `ca8.....40` group each (8 or 12 bytes), and the store changes from `4e45/4e84` to
  `4e04/4e05` [meas]. 0 of 4 held out.
- Moves: the vendor does not reorder loads; rotation by k emits one move group per wrapped value (rot 1: 1, rot 3: 3,
  rot 4: 4, reverse: 7) and stores from a later start register. dup = add + one move [meas]. Move dst/src not decoded.

### Store data register (bits 25, 26, 27) [fit]
mov_0..3 store from R1, R3, R4, R7 (data = 1, 3, 4, 7): **bit 27 = weight 4**, 4 of 4 (fitted on these). When the stored
block reaches past R8 (mov_1..3) the vendor also changes the start group (`5b06/4b06 a306|a307`) and store bits 52-56
(`ac` -> `bc/ec/fc`) [meas]; mov_0 (R1..R8) changes neither.

### The 10 aluown programs against these facts
- p01, p05-p10 (sub d = 5..8): encoding = vendor sub (byte for byte with bit 45; ours lacks 45, as the batch 3 subs that ran).
  dst weights confirmed [meas]; p10 (bit 59 alone = R8) now has vendor support (weight 8, 4 groups). No prediction known wrong.
- p02 (mul d7): = vendor imul form. Not known wrong.
- **p03 (8-byte add): the encoding is now the vendor one except bit 45**, which every vendor add here has (our p03 has
  extra=()). Not known wrong, but `extra=(45,)` would make it identical to vendor bytes. Bit 18 = 0 fits the shell rule
  (the aluown shell ends with `1c0b0080 1c030080`) [guess that the rule carries over].
- p04 (mad as mul + sub spacer + add): valid, but the vendor does `a*b+c` in one 12-byte group (imad above).
- p05-p07 (store data 1, 2, 3): bits 25-26 confirmed; p06/p07 store blocks reaching R9-R11 is exactly the case where the vendor
  also changed the start group and store bits 52-56 (mov_1..3); aluown leaves them. Risk, not shown wrong (in the batch 3
  shell R9-R11 already exist as address registers).

## Mini compiler: spec (target: `v[b+32k+o] = a*b+c` style, uint, no branches)
Input: `rN = v[b + 32k]`, `rN = rA op rB` (op in + - * & <<, constants), `v[b + 256 + 32k] = rN`.
Output: a USC program for the batch 3 shell (rawcompute / asmrun):
1. Start group, address group, load: **vendor bytes copied** (only count, stride, words of the load are decoded,
   via `asm.ld`). Loaded block at C..C+n-1 (load bits 61-63, tag 6).
2. One ALU group per operation: `sub`, `mul`, `and`, `shl` [meas, run on the GPU, destination t or D only];
   destination field 19, 41, 53 [test on vendor code, never run as our own code]; add = first 8 bytes of sub with the
   end bit [inf, not run]; constants: 12-byte mul with bit 28 = 0 and a slot number [meas], slot contents not decoded.
3. One store: count, stride [test], data register bits 25-26 [test, registers 0-3 only]; S, F and the other bits
   **copied from the vendor store**.
4. End groups `1c0b0080 1c030080` / `1c070080 1c030080` from bit 8 of the last memory group [meas, 126 of 126].
Register allocation: inputs C..C+n-1; each result in the register of its store slot (consecutive, starting at 0-3);
intermediates in t (0) or D; stay below the address registers (batch 3: R9-R11). PDS +0x14: probably the register
count rounded up to 4 [inf].
Missing before `a*b+c` runs as our own code: one GPU run of `add R? = Ra + Rb` with a destination other than t/D, the
store data bits above 26, and filling constant slots. The new batch settles the add/float fields, not the last two.

### Encoding table after batch 4 (mini compiler)
| Operation | Encoding fields | Confidence |
|---|---|---|
| add Rd = Ra + Rb (a <= b) | 8 bytes = sub's first 8 bytes + bit 63; dst 19, 41, 53, 59; a 15, 38, 37, 40; b 6, 16, 17, 36; bit 45 = 1; bit 18 = 1 iff the program ends with the store | vendor bytes 11/11 [meas]; held-out 3/3 + 1/2 [test]; never run as ours |
| add, 12-byte form | 8-byte add without bit 63 + third word `980a8c84` (bit 87 = 1 iff first load `4ec1`) | [fit], held-out misses only on 87 |
| sub Rd = Rx - Ry | 12 bytes (asm `sub`); sources sorted into a/b; bit 84 = negate a field, 85 = negate b field; dst as add | isub_623 byte for byte; [fit] 4/4; batch 3 subs ran on the GPU |
| mul Rd = Ra * Rb | 12 bytes (asm `mul`); a 42, 61, 57, 74; b 6, 16, 17, 36; dst as add | [meas] 4/4 up to 18/87; held-out 1/1 |
| mad Rd = Ra * Rb + Rc | mul + c in 15, 38, 37, bits 5, 13, 14, 23, 35 as vendor imad | [fit] 6 groups; held-out 2/3 (miss = flag bits) |
| int constant K | small K: bit 27 = 1, bit 7 = 1, index in b (table not decoded); large K: bit 28 = 0, slot in b, slot filled from undumped memory | [meas] raw only; NOT encodable |
| float add/mul/fma, neg/abs, conversions, moves | forms listed above | not decoded; held-out 0 |
| store data register | bits 25, 26, 27 = weights 1, 2, 4 | [fit] 4/4 (mov) + 35/35 earlier; beyond R8 the vendor also edits 52-56 |
