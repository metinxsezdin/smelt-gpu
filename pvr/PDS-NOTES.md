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

**Why one of 9, 11, 13, 15 is needed** (inferred, strong; not proven by a run):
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

Still the vendor's for a dispatch: the programs and data of blocks 2-4 (va.bin 17, 12, and 4 for
0x8000020700), the USC program in va.bin 11, the context programs (va.bin 8, 6), FW command words 0x08-0x14, 0x50.

## 5. Runs that would settle the open points (fewest first)

Each is one `rawcompute --submit`; check all 1024 words.
1. **mask 0xe35910** (traced set + 11). Expect 1024 right. Proves 11 is the missing buffer. If 0: run 0xe37910 (+13), then 0xe3db10 (+9, +15), stop at the first success.
2. **Our own tables**: write `pds.py build` output for the 0x8000371000 stream, 0xda0001d680/d700/d780, 0xda0001f000, 0x8000020c00 and the 10 constant words into zeroed buffers, and leave va.bin 14, 22, 23 out (needs a small change in rawcompute: load these from a file instead of va.bin). Expect 1024 right.
3. **Without block 2** (stream with blocks 0, 1, 3, 4 moved up): tells whether the second shared-data program (va.bin 4 @0x20700, 11, 17) is needed at all.
4. **Without blocks 3 and 4** (zeros after block 1/2): tells whether the type-3 blocks (va.bin 12) are needed; if they are the stream end, expect a hang risk: run last, only with a 2 s timeout.
5. Optional: kernel data[0] = start address instead of the end word, same program: tells which path the jump takes.
