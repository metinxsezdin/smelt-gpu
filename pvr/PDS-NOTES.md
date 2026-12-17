# PDS programs and compute start tables (D-Series)

Offline study of the sub_3_4 compute captures (scratchpad `pvrcompute/out`: a1, a2, g2, g5, off, op, pad;
g5 has a log only, no memory dump). No GPU run was made for this. Tool: `pvr/tools/pds.py`
(`dis`, `show DUMP LOG`, `build`, `check DIR`).

Public sources used: Mesa `src/imagination/csbgen/volcanic/cdm.xml`, `pdsc/pdsc_isa.h`,
`pdsc/pdsc_isa_pack.h`, `pdsc/pdsc.h`, `pdsc/pdsc_internal.h`, `vulkan/pds/pvr_rogue_pds_defs.h` and
`pvr_rogue_pds_encode.h` (about 0.2 MB in all); TI kernel `include/volcanic/rgx_fwif_shared.h`,
`hwdefs/volcanic/km/rgx_cr_defs_km.h`, `include/volcanic/rgx_fwif_alignchecks.h`.
"Volcanic" in Mesa is the family name the D-Series kernel headers use too.

## The chain (measured: same in all 6 dumps except the noted words)

```
FW command +0x18 -> control stream 0x8000371000 (5 blocks of 8 words, 0xa0 bytes)
  block 0  shared-data program: code 0xda0001d680, data 0xda0001f000 (va.bin 14, 23)
           dout.D 8 words from 0x8000391000 (constants, va.bin 22)  -> common store, ao 6
           dout.D 3 words from 0x8000020c00 (descriptor, va.bin 4)  -> common store, ao 0, last
  block 1  the kernel: code 0xda0001d700, data 0xda0001d780 (va.bin 14); word 3 = workgroups - 1
           jump? 2 / dout.U end-word end / dout.W ptemp64[0] / dout.U shader 0xe000249280 / halt?
  block 2  second shared-data program: code 0xda0001ef00, data 0xda0001ee80 (va.bin 17)
           dout.D 8 words from 0x8000020700 (va.bin 4) -> common store, ao 0, last
           dout.U 0xe00023aa80  = USC code in va.bin 11 (0x7c bytes, ends with the end group)
  block 3, 4  type 3 blocks: code 0xda00019b00, data 0xda00019a80 (va.bin 12)
           jump? 2 / halt? / dout.V data {1, 0} end / halt?
```

## 1. PDS code words against Mesa

Test: decode each word with the field layout, then check that (a) every data index it names lies inside
the data area the stream gives for it (K0 data size), (b) the data words it reads decode to values that
point into an existing buffer or match the buffer contents (for example bsize = number of descriptor words).
Applied to the 3 dispatch programs, the 2 copies, the 6 context programs and the other programs found in va.bin 8 and 12.

| Word | Mesa Volcanic (DOUT_EXT) | Mesa Rogue | Result |
|---|---|---|---|
| f0001000, f4001810, f4001812, f0001b01, f8003012, f4001002, f0001001, f0001811, f400401a, f4001003 | opcode 0xf = DOUT; cc bit 27, end bit 26, src0 bits 3-9 (64-bit register), src1 bits 10-17, dst bits 0-2 | src0 bits 8-14, src1 16-23 | **Volcanic fits** with one difference: src1 = 2 x data word index (f0001000 must read data[2] = 0x1000c008, field is 4). Rogue fails: f0001000 would read src0 = 16, data[32..33], outside a 6-word area. |
| dst values | 0 D, 1 W, 2 U, 3 V | same | fits: D reads DMA descriptors, U reads USC addresses, W reads ptemp64[0] (field 0x60 = Rogue's PTEMP64 base 96) |
| end bit | last DOUT of a program | same | fits in 2-word programs; in the kernel program `f4001002` has it at index 1, on the path the jump skips |
| dcb40002, dcb40003 | SP class, cc 1, sub-op 9 = idiv | same | **does not fit**. Inferred: conditional jump to instruction N (low bits). Reason: in 0xda00019b00 and the context programs a `d2800000` stands at index 1 and code follows it, so something must jump over it; the target is always a real instruction. The condition is unknown. |
| d2800000 | SP sub-op 5 = release | same | **does not fit** as release. Inferred: halt (last word of every program that does not end with `dout ... end`). Mesa halt would be d3000000. |
| d1300002 d1340040 d3b3000c b18cd015 e0650207 d0000067 d0800000 (va.bin 8, 0x12d70) | wdf?, stmc?, add32?, ddmad?, ld? | | not studied; not part of the dispatch |

The DOUT data formats (Mesa `pdsc_isa_pack.h`) fit the data words:
- DOUTD src0: sbase bits 0-39, doffset 40-52. src1: last 31, store_dest 28 (1 = common store), cmode 26-27, ao 13-25, bsize 0-11 (in 32-bit words: 3 for the 3-word descriptor, 8 for the constants).
- DOUTU src0: exe bits 0-31 = (USC address - 0xe000000000) >> 2, sample_rate 33-34, temps 35-40 (x4).
- Data size in K0 and in PDS1 registers is in units of 4 words (6 of 6 programs: words used <= 4 x size).

## 2. The words, one by one

**Kernel PDS data 0xda0001d780** (6 words; a second copy at 0xda0001d880 with code at 0xda0001d800, not referenced by the stream):
- [0] 0x000924c9 = (last code word - 0xe000000000) >> 2 (measured, see HANDOVER). It is read by `dout.U ... end` at index 1, the path the jump skips in the normal case (inferred). Not 4-aligned as an exe address, so its meaning as a start address is open.
- [1], [2] = 0: high half of [0], and that DOUTU's src1.
- [3] 0x80000001: DOUTW control: last, ao 0, bsize 1. Copies ptemp64[0] (hardware value, probably the workgroup id, inferred) into USC register 0.
- [4..5] 0x000924a0, 0x0000000c: DOUTU: shader 0xe000249280 (measured), sample_rate 2, temps 4 (field values; meaning inferred from Mesa).

**Shared-data PDS data 0xda0001f000**: {0x8000391000 | 0x1000c008 | 0x90000003 | 0x8000020c00}: two DMAs as in the chain above. All 6 words explained.

**Descriptor 0x8000020c00**: address low, address high, size in bytes (0x1000). With offset 256 only the address changed (measured). 3 of 3.

**Constants 0x8000391000**: 0x1023 ... 0x10ef (the 7 multiply constants, measured with the sub/mul model), 0x400 (= 1024, inferred: element count), then 0x40010080, 0x00371000. Only the first 8 words are DMA'd (bsize 8), so the last two are not read by this job (inferred: leftovers of the same suballocator; 0x...371000 is the stream address).

**Control stream, 21 non-zero words** (Mesa `cdm.xml` KERNEL0-2 fit words 0-2 of each block; the rest of Mesa's 14-word kernel does not fit 8-word blocks):
- 10 words K1/K2 (5 blocks): PDS data/code heap offsets, measured by following them. K1 low bits 0x2, 0x0, 0xa, 0x4, 0x6: Mesa sd_type (bits 2-3) gives USC for block 2 (it starts a USC task, fits) and PDS for 3/4; bit 1 unknown.
- 5 words K0: block 0, 2 = 0x4 (data size 2); block 1 = 0x1085 (usc_target 1, data 2, temps 1, unified size 1); blocks 3, 4 = 0xc8000002, 0xd8000002 (type 3, not in Mesa; bits 27-28 differ; data size 1). Data sizes fit (measured), other fields inferred.
- block 1 word 3 = workgroups - 1 (measured, 1/2/5). In a1 it is 0, so not counted in the 21.
- block 1 word 7 = 0x01f00000: fits Mesa KERNEL9 workgroup_size_x bits 20-29 = 31, i.e. 32 - 1 (inferred).
- unknown: word 6 of every block (0x02000001, 0x1000, 0x02000001, 0x10000000, 0x10000000).
- Explained: 18 of 21 field-level (13 measured, 5 inferred); 6 words have unknown parts (word 6 x5, K1 bit 1).

**Why one of 9, 11, 13, 15 is needed** (inferred, strong; not proven by a run; superseded by section 5):
block 2 starts USC code at 0xe00023aa80, which is in **va.bin 11** (0xe00023a000). The trace in HANDOVER missed it because the address is stored >> 2 (0x0008eaa0). Mask 0xe37110 (adds 13 only) lacks 11 and failed; 0xe3fb10 has it and worked. Index 9 (0x8000120000, all zero) and 15 (0xed00000000) are not referenced in any encoding by anything in the chain (search: full 64-bit, low 32 bits, offset, >>2, >>4 from heap bases 0x80/0xda/0xe0, over all dumps, FW command and context data; the only hits were opcode-like values inside USC code). Index 13 is referenced only from PDS tables in va.bin 14 at 0xda0001a000.. that the stream does not use. Index 6 (0xe000210000) is used by the context store/resume programs only (USC 0xe000210300 ...), which run on preemption.

## 3. Context data and FW command

**Context data** (0x78 bytes of 129.0) = `RGXFWIF_CDM_REGISTERS_CSWITCH` (TI `rgx_fwif_shared.h`), 64-bit registers, layout from `rgx_cr_defs_km.h` (code bits 4-31, data bits 36-63, both PDS heap offsets):

| Off | Register | Value | Meaning |
|---|---|---|---|
| 0x00 | CDM_CONTEXT_PDS0 | code 0x10330, data 0x10300 | context store program: dout.W {0x8000024000, 0x4000}, dout.U 0xe000210300 (va.bin 6). 0x8000024000 is a GPU-only 0x19000 buffer. |
| 0x08 | CDM_CONTEXT_PDS1 | 0x81000083 | data 3 (x4 words), temps 2, unified 2, usc_seq_dep 1 |
| 0x10 | CDM_TERMINATE_PDS | code 0x103b0, data 0x103a0 | `dout.V {1,0} end; halt?` (same as stream blocks 3/4) |
| 0x18 | CDM_TERMINATE_PDS1 | 0x80400081 | data 1, temps 2, alloc_type 1, usc_seq_dep 1 |
| 0x20 | CDM_RESUME_PDS0 | code 0x103f0, data 0x103c0 | resume: same buffer, USC 0xe0002104c0 |
| 0x28 | CDM_CONTEXT_PDS0_B | code 0x10380, data 0x10350 | second store program, buffer 0x800003d000 |
| 0x30 | CDM_RESUME_PDS0_B | code 0x10430, data 0x10400 | second resume, USC 0xe000210574 |
| 0x38-0x77 | | 0 | |

The low 1 in some data fields (0x10301) is outside the register mask. The 2nd and 3rd compute context get the same programs at 0x11130.. and 0x11f30.. (one set per context). All in va.bin 8. Context data: 7 of 7 registers explained (field names from headers, values decoded; program purpose inferred).

**FW command** (0x78 bytes, identical in all 7 logs). `RGXFWIF_CMD_COMPUTE`: size 0x78 and sCDMRegs at +8 come from the alignment table we send (0x78, 8). The struct itself is not in the TI tree.

| Off | Value | Meaning |
|---|---|---|
| 0x00 | 0, 0 | header before sCDMRegs (unknown, zero) |
| 0x08 | 0x000d8c00 | unknown (no matching register field in the km headers) |
| 0x0c, 0x10, 0x14 | 0x20, 0x20, 0x20 | unknown |
| 0x18 | 0x8000371000 | control stream base (measured) |
| 0x20 | 0x8000056000 | GPU-only 4 KiB buffer; inferred: context state base |
| 0x28 | 0x01402083 | decodes cleanly as a PDS1 register: data 3, temps 2, alloc size 4, alloc type 1, unified 2, the same sizes as the resume programs. Inferred: CDM_RESUME_PDS1 (Rogue's FW interface has a cdm_resume_pds1 field, from memory, not fetched) |
| 0x30 | 0x8000023000 | GPU-only 4 KiB buffer, unknown |
| 0x50 | 1 | unknown (HANDOVER calls it +0x54; word 20 of the dumped 0x78 bytes) |

## 4. Builder

`pds.py build` makes, from wg, buffer address, size, shader address, code length and constants address:
kernel PDS code + data, shared-data PDS code + data, descriptor and the whole 0xa0-byte stream (blocks 2-4
copied as constants because they point at vendor programs). `pds.py check DIR` reads the inputs back from
each dump and compares: **6 of 6 dumps byte for byte** (a1, a2, g2, off, op, pad; g5 has no dump, its FW
command matches). Not varied by the captures, so not tested: code length (all 168), constants address,
shader address, size. The kernel PDS code and words 0x80000001, 0xc of its data are fixed.

(Superseded by section 6 for `pds.py own`.) Still the vendor's for `build`: the programs and data of blocks 2-4 (va.bin 17, 12, and 4 for
0x8000020700), the USC program in va.bin 11, the context programs (va.bin 8, 6), FW command words 0x08-0x14, 0x50.

## 5. What the job can reach (offline, `pvr/tools/reach.py VA_BIN [MASK...]`)

Walk from the FW command and the context data: stream blocks (K1/K2, K0 data size x 4 words), PDS code up to the
first zero word, each DOUT D (sbase .. + 4 x bsize), each DOUT U up to the USC end group `1c030080`. Same result in
va.bin, a1, off, g2 (30 ranges). The walk depends on inferred decodes (halt?, jump?, end group); the mask results
below are measured.

| va.bin | Reached bytes | From |
|---|---|---|
| 4 0x8000020000 | +0x700..+0x720 (8 words {1,0,0,0,0,0,0,0x8000}); +0xc00..+0xc0c (descriptor) | block 2 DOUT D; block 0 DOUT D |
| 8 0xda00010000 | +0x300..+0x43c: 5 context PDS programs + data | context data (preemption) |
| 6 0xe000210000 | +0x300..+0x628: 4 context USC programs | context PDS programs (DOUT U) |
| 11 0xe00023a000 | +0xa80..+0xafc (0x7c bytes USC) | block 2 DOUT U, stored >> 2 (0x8eaa0) |
| 12 0xda00019000 | +0xa80..+0xa90 data, +0xb00..+0xb10 code | blocks 3, 4 |
| 14 0xda0001a000 | +0x3680..+0x3688, +0x3700..+0x3714, +0x3780..+0x37a0 | blocks 0, 1 |
| 16 0xe000246000 | +0x3280..+0x3328 (shader, 168 bytes) | block 1 DOUT U (also its end-word path, inside it) |
| 17 0xda0001e000 | +0xe80..+0xea0 data, +0xf00..+0xf08 code | block 2 |
| 22 0x8000391000 | +0x00..+0x20 (constants) | block 0 DOUT D |
| 23 0xda0001f000 | +0x00..+0x20 | block 0 data |

Not reached: 0, 1, 2, 3, 5, 9, 13, 15, 18, 19, 20. Search for any encoding (64 bit, low 32, heap offset, >>2/3/4 of
address or offset) of an unreached buffer inside the reached PDS data, code and DMA sources: **0 hits** once values below
0x8000 are ignored (22 small words: the multiply constants 0x1023..0x10ef, 0x400, sizes 0x1000; they "point" into every
buffer that starts at a heap base, such as 15 = 0xed00000000, and are no evidence). Not covered: USC code (undecoded
fields may hold addresses), the DOUT W targets 0x8000024000 / 0x800003d000 (not in va.bin), anything hardware or
firmware reads through a heap base register.

Masks (run results from HANDOVER; "lacks" = reached buffers missing):

| Mask | Result (measured) | Lacks |
|---|---|---|
| 0xffffff | works | none |
| 0xe3fb10 | works 5 of 5 | 6 |
| 0xe35110, 0xe3511f | 0 words | 6, 11 |
| 0xe35150 | 0 words | 11 (has 6) |
| 0xe37110 (+13) | 0 words | 6, 11 |

- **Explained (inferred, fits 6 of 6 masks):** every failing mask lacks 11, both working ones have it. 0xe35150 is the
  cleanest case: it has everything reached except 11. 6 is reached only through the context store/resume programs
  (inferred: they run on preemption only); that the job works without 6 is measured (0xe3fb10).
- **Not explained:** 9, 13, 15 are in every working mask, so no run separates them from 11. The walk finds no use of them;
  15 lies in heap 9 "PDS Indirect State" (heap names from the 6.25 calls), a heap the hardware could read without a
  pointer we can see (hypothesis only). Also unexplained: why a missing block-2 program (block 2 comes after the kernel
  in the stream) leaves the kernel's words unwritten with a signalled fence; whether 8 is needed (always in the masks).
  Mask 0xe35910 (reached set) decides the first point.

## 6. Our own structures at our own addresses (`pds.py own`, `rawcompute --submit-own`)

`pds.py own OUT ...` writes a va.bin-format file (u64 va, size, flags, data; flags bit 32 = control stream). Chosen
addresses, one page each (asserted in `own_layout`):

| Address | Contents | Heap, why free |
|---|---|---|
| 0x8000400000 | control stream (5 blocks) | general (0x8000000000 + 0x2000000000, first 0x20000 reserved); past every vendor buffer (va.bin ends at 0x80003b1000, NOREAD at 0x8000363000) and rawcompute's 4 buffers. FW command +0x18 is 64 bit. |
| 0x8000401000 | descriptor +0x000, constants +0x100, block-2 DMA words +0x200 | general; DOUT D sbase is 40 bit. 256-byte aligned like the vendor's. |
| 0xda00100000 | PDS: sd code/data +0x000/+0x080, kernel +0x100/+0x180, block 2 +0x200/+0x280, blocks 3-4 +0x300/+0x380 | PDS code and data (0xda00000000 + 4 GiB, first 0x10000 reserved); K1/K2 hold bits 4-31 of the heap offset; 0x80 aligned like the vendor's; vendor PDS buffers end at 0xda0003f000. |
| 0xe000400000 | kernel USC code (with `--code`) | USC code (0xe000000000 + 0xfe000000, first 0x210000 reserved); exe = offset >> 2 in 32 bits; vendor USC ends at 0xe00024a000. |
| 0xe000401000 | block-2 USC `1c030080` (with `--b2 end`) | same |

Options: `--tail vendor` keeps stream blocks 2-4 pointing at the vendor PDS programs; `--tail ours` (default) builds them
(block 2: `f0001000 f4001812`, data {DMA words, 0x90000008, 0, USC >> 2}; blocks 3-4: `dcb40002 d2800000 f4001003
d2800000`, data {1, 0}); `--b2 vendor|end|none`; `--consts`; `--expect` (vendor model) / `--expect-base` (mkraw file,
products recomputed with the constants; multiplier k = consts[k-1], k = 0 is 4097: inferred).

Offline checks (no GPU):
- `pds.py check`: 6 of 6 captures byte for byte (unchanged).
- `pds.py owndumps`: our placement built from each capture's inputs, compared with the vendor structures word by word:
  **6 of 6**, 100 words each, 13 differ and all 13 are moved-address encodings (10 stream K1/K2, 2 sd data, 1 block-2 data).
- `pds.py owncheck FILE`: decodes the file again.
- `rawcompute --check-own` (built for the Mac too): accepted 7 planned file/mask pairs; refused 5 bad files (overlap with
  itself, with a va.bin buffer, with a rawcompute buffer, no stream record, unaligned record).

Still the vendor's with `--tail ours --code`: the block-2 USC program (va.bin 11, unless `--b2 end/none`), the context
programs (va.bin 8, 6: from the create-context data), the code around our operations inside the chain programs (asm.py
template), the 8 block-2 DMA words and the constant values (copied, meaning unknown), K0/word 6/word 7 values, FW command
and context data.

## 7. Blocks 2, 3, 4

- **Block 2** (measured words; meaning inferred): K0 = block 0's, K1 low bits 0xa = Mesa sd_type 2 = USC. Its PDS program
  DMAs 8 words {1, 0, 0, 0, 0, 0, 0, 0x8000} from 0x8000020700 into the common store at 0 and starts a 0x7c-byte USC program
  at 0xe00023aa80 with 0 temps. That program: one 3-word group (`78..`), one 2-word group (`1c..`), three 4-word memory
  groups (`4e`), a 1-word group `1ca00180`, three more `4e` groups, end `1c030080`. The `4e` groups have bits 120-121 = 3
  (the value seen only in gl_WorkGroupID/GlobalInvocationID loads: "another memory space", ISA-NOTES) and do not fit the
  decoded load/store templates (words per element 0, stride 2816), so they are not decoded.
  Evidence from the masks: 0xe35150 lacks only this code (va.bin 11) and nothing of the kernel's output arrived, although
  block 2 comes after the kernel in the stream. Its DMA writes common-store words 0-7, where block 0 put the descriptor
  (0-2) and constants (6-7). Inferred: block 2 is a task after the kernel that the output depends on, or its missing code
  aborts the whole job. Two readings, separated by run 7 below: (a) a fault/abort from the unmapped code (then an empty
  program is enough); (b) real work such as a write-back of the kernel's stores (then the empty program gives 0 words).
- Constants page 0x8000391000 words 8-9 {0x40010080, 0x00371000} decode as Mesa STREAM_LINK0/1 to 0x8000371000 (bit 16
  unknown). Inferred: that page is a stream chunk of the vendor's allocator, not unrelated leftovers.
- **Blocks 3, 4**: type 3 (not in Mesa), same program and data: `jump? 2; halt?; dout.V data[0:1] = {1, 0} end; halt?`.
  The core `dout.V {1, 0} end; halt?` is the same as CDM_TERMINATE_PDS (0x103b0) in the context data. Mesa: DOUTV is the
  write-back interface to the data master ("the VDM must have a corresponding entry in the control stream indicating when
  it should wait for the PDS"). Inferred: blocks 3 and 4 are the stream's terminate / write-back pair (K0 bits 27-28 = 1 and
  3, K1 bit 1 differs: two phases?). Supporting (inferred): a zero block after block 4 would fetch PDS code from heap
  offset 0 = va.bin 0, which 0xe3fb10 does not load, and that mask works. Dropping them risks the CDM reading zeros as
  more blocks: not built, not planned.
- **Our own block-2 program from decoded instructions:** only the end group `1c030080` is decoded, so the only possible
  version is a one-group program that does nothing (`--b2 end`). A one-group program has never been run. `--b2 none`
  leaves block 2 out (the vendor never did).

## 8. Run plan (runs 1-7 done, see section 9; 8 and 9 not approved; iOS shut down, `ps -A -o NAME | grep -c ^libikernel` = 0 first)

Files in /data/local/tmp/pvrt: `rawcompute` (pvr/build), `va.bin` (= pvrcompute/va_compute.bin), from scratchpad `own/`:
chain5.bin, chain5.txt, chain5_same.txt (= chain5.txt), vendor_k1.txt, vt.own, vt_s.own, ot.own, ot_k1.own,
ot_chain5.own, ot_c5_b2end.own, ot_c5_nob2.own. Each run: expect `RESULT words=1024 expected=1024 written_outside=0`
unless said. Run `--check-own FILE MASK` (no device) before each `--submit-own`. Stop at the first unexpected result.

1. Control: `./rawcompute --submit 0xe3fb10 chain5.bin chain5.txt` (exact repeat, 5 of 5 before). Not 1024: stop.
2. `./rawcompute --submit 0xe35910 chain5.bin chain5.txt` (reached set; 9, 13, 15 out). 1024: 11 was the missing
   buffer, 9/13/15 unneeded, go on. 0: one of 9/13/15 is needed: do run 3, then run 10 instead of 4-9, and redo 4-9 with
   the needed buffer added to their masks. Risk as the 4 failed masks (fence signalled, nothing written, no fault).
3. `./rawcompute --submit-own vt.own 0x3bb10` (blocks 0-1 ours, stream moved; 14, 22, 23 out; vendor code; 9/13/15 in).
   1024: our stream, PDS programs, descriptor and constants are what ran. 0: split with
   `./rawcompute --submit-own vt_s.own 0x3bb10` (same but stream at 0x8000371000): 1024 there = the stream move is the
   problem, 0 = the PDS/DMA addresses. Risk medium: first stream and PDS outside the vendor's buffers.
4. `./rawcompute --submit-own ot.own 0x10900` (all PDS and DMA sources ours; vendor 8, 11, 16). 1024: blocks 2-4 ours work.
5. `./rawcompute --submit-own ot_k1.own 0x10900 vendor_k1.txt` (only change vs 4: constant 0 = 0x2023). Prediction:
   words 320..351 = v[32+b] x 0x2023, the other 992 as in run 4. If 320..351 stay v[32+b] x 0x1023 (FIRST WRONG at 320):
   the multiplier does not come from the DMA'd constants.
6. `./rawcompute --submit-own ot_chain5.own 0x900 chain5_same.txt` (our chain5 code moved to 0xe000400000, no 16). 1024:
   code and end word work at another address. 0: the code depends on its address.
7. `./rawcompute --submit-own ot_c5_b2end.own 0x100 chain5_same.txt` (block-2 USC = our end group; vendor only 8).
   1024: reading (a) of section 7, the vendor block-2 program is not needed. 0: reading (b), it does work the output
   needs. Risk medium-high: a one-group program has never run.
8. Only if 7 gave 0, and only to see whether a stream without block 2 is accepted:
   `./rawcompute --submit-own ot_c5_nob2.own 0x100 chain5_same.txt`. A 0 cannot tell "block 2 needed" from "4-block
   stream invalid"; only 1024 is informative. Risk high (stream shape never seen); may be skipped.
9. Only if 7 gave 1024: `./rawcompute --submit-own ot_c5_b2end.own 0 chain5_same.txt` (no vendor buffer at all; the
   context programs missing). 1024: no vendor buffer needed except the template code inside chain5. Risk highest: a
   preemption during the job would fault.
10. Only if run 2 gave 0: `./rawcompute --submit 0xe3d910 chain5.bin chain5.txt` (+15, PDS Indirect State). 1024: 15 is
    the second needed buffer; 0: try 9 or 13 in a later, separately approved run.

## 9. Runs of section 8 on the phone (2026-12-17, iOS off) [meas]
Runs 1-7 in order, one time each: **7 of 7 as predicted**, every one `words=1024 expected=1024 written_outside=0`, no fault, no reboot.
- Run 2: buffers 9, 13 and 15 are not needed; with run 1 and the earlier failed masks, 11 was the missing one.
- Runs 3, 4: our control stream, PDS programs, descriptor, constants and DMA sources work at our own addresses.
- Run 5: changing only constant 0 in our DMA source changed words 320..351 as predicted: the multiplier comes from the DMA'd constants.
- Run 6: the chain5 code works at another address (0xe000400000).
- Run 7: reading (a) of section 7: the vendor's block-2 program is not needed; an end group alone is enough.
The only vendor buffer left is 8 (context programs, mask 0x100); the template code inside chain5 is also vendor code.
Runs 8 (now pointless) and 9 were not made. Each result is a single run.
