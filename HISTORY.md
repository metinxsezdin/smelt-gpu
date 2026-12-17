# History of the work up to the afternoon of 2026-12-17 (start with HANDOVER.md; parts below are out of date)

Split on 2026-12-17 from the private repository `idroid-pixel10-handover` (iDroid patches, benchmarks and the signing key stay there). Commit IDs
and sections named in the text below may refer to that repository. Start at "PVR: START HERE" at the end.

## Device

| | |
|---|---|
| Phone | Pixel 10 Pro (`blazer`), Android 17, kernel 6.12.81 |
| SoC | Tensor G5: cpu0-1 little, cpu2-6 mid, cpu7 big. The P set is cpu2-7. |
| GPU | PowerVR D-Series DXT-48-1536 MC1. Imagination's proprietary driver 26.1, Vulkan 1.4. Has `VK_EXT_attachment_feedback_loop_layout`, `VK_EXT_shader_tile_image` and `dynamic_rendering_local_read`. No `VK_EXT_external_memory_host`. |
| RAM | 16 GB |
| adb serial | `56111FDCH00BS1` |


## PowerVR reverse engineering (started at the user's choice; not expected to fix the lag)

- `pvr/ioctllog.c`: LD_PRELOAD logger of pvrsrvkm bridge calls, run with our own Vulkan probe from `adb shell` (no root). `pvr/bridge.log`: first capture, two 256 MiB vkCmdFillBuffer submits.
- 271 bridge calls, 40 distinct group.function pairs. All ioctls returned 0; the PVRSRV error inside each output buffer was not checked.
- Connect call 1.0 carries build 6967606 (0x6a5136) and version 26.1 (0x1a0001), the same as Vulkan's driverVersion.
- 137.4 (in=112) was called twice, once per fill: very likely the transfer/compute submit. It carries user pointers and a 56-byte (0x38) size, probably the GPU command. Inferred, not confirmed.
- Not tested: whether the ioctls work from the app's SELinux domain when called directly.
- Next: dump what 137.4 points to, vary the fill value/size/address and diff, then replay a fill without the vendor libraries.

### PVR step 2, first decode (transfer fill)

- `pvr/fill.c VALUE SIZE OFFSET` plus `pvr/ioctllog4.c` (`PVRDUMP=file`) dump all GPU-shared mappings at submit 137.4. Read them directly: process_vm_readv fails on driver memory and the first dumps were mostly zero.
- The 56-byte command passed to the kernel does not change with value, size or offset. The real command is in a 128 KiB GPU-shared mapping, from offset 0:
  - `+0x58`: fill value.
  - `+0x0c`, `+0x24`, `+0x54`: 0x7f for 64 KiB, 0xff for 128 KiB. Fits "rows - 1" with 128 pixels x 4 bytes per row (512 bytes).
  - `+0x34`: low 32 bits of the destination GPU address (offset 4096 adds 0x1000).
- One run per setting, plus one repeat of the base case. The other words are not decoded.
- Next: patch these words in our own process just before the submit and check the result, then submit without the vendor libraries.

### PVR: verified by changing what the GPU runs (stage 3 started)

- **Fill command:** changing `+0x58` just before the submit made the GPU write our value (cafebabe instead of 11223344), 3 of 3 runs (`pvr/patch.c`, `pvr/fill2.c`).
- **Compute machine code found.** `pvr/comp.c` runs `v[x] = OP(x, K)`; `pvr/dumplib.c` dumps GPU-shared memory before the submit. The code was at offset 0x3280 of a 16 KiB mapping.
  - The constant K is not in the code. It sits in a separate block (offset 0x0c of a 128 KiB mapping), the same for every operation.
  - Operation bytes, after a common 60-byte prefix and before the common suffix starting `b02c5c11`:
    - add `704c906010009081`
    - and `78b801202008a6a5`
    - xor `78b8617d210826204080009a`
    - mul `702c502015009801990a0c84`
  - Instruction boundaries and fields are not decoded.
- **Verified:** swapping only add's 8 bytes for and's in GPU memory turned x+K into x&K, 3 of 3 runs (`pvr/oppatch.c`).
- The vendor driver still does the setup, memory and submits. Nothing runs without it yet.
- Next: many one-operation shaders to map the instruction encoding (compare with Mesa's Rogue ISA description in src/imagination/pco), and the fill submit without vendor libraries (stop iOS first).

### PVR: status and roadmap

Goal chosen by the user: a native PowerVR Metal driver inside iOS, all stages.

| Stage | Status |
|---|---|
| 1. Record the kernel calls | Done |
| 2. Fill memory without the vendor libraries | Command decoded and verified; the vendor driver still submits it |
| 3. Run our own compute shader | Code location and 4 operations found; instruction format not decoded |
| 4. Draw a triangle (tiler, vertex and pixel stages) | Not started |
| 5. Shader compiler and Metal layer for iOS | Not started; the largest part |

- **Next, safe with iOS running:** generate hundreds of one-operation shaders, dump and diff their code, and compare with Mesa's Rogue ISA (`src/imagination/pco`). It is unknown whether this core's ISA resembles Rogue's.
- **Next, needs iOS shut down first:** send the fill through the bridge directly. A bad command can reset the GPU, crash iDroid or reboot the phone.
- **Expectations told to the user:** months to years of work, no promise that it can be finished, and no expectation that it fixes the Control Center lag. The heavy frames look limited by GPU shading, which a native driver does not remove.
- **Fragile by design:** the connect call carries the driver build (6967606). A Pixel update may change the bridge and the command formats.

### PVR: running the tests on the Mac

All of it runs from `adb shell`, without root and without touching iDroid. With NDK 29 (`$NDK_BIN` = its `toolchains/llvm/prebuilt/darwin-x86_64/bin`):

```sh
CC=$NDK_BIN/aarch64-linux-android33-clang
$CC -O2 -o fill2 fill2.c -lvulkan;  $CC -O2 -o comp comp.c -lvulkan
$CC -shared -fPIC -O2 -o libpatch.so patch.c
$CC -shared -fPIC -O2 -o libdump.so dumplib.c
$CC -shared -fPIC -O2 -o liboppatch.so oppatch.c
$NDK/shader-tools/darwin-x86_64/glslc -O -o add.spv sh/add.comp     # same for c1 c2 xor and mul
# push to /data/local/tmp/pvrt, chmod 755 the programs, then on the phone:
PVRFROM=0x11223344 PVRTO=0xCAFEBABE LD_PRELOAD=$PWD/libpatch.so ./fill2 0x11223344 65536 0
PVRDUMP=d.bin LD_PRELOAD=$PWD/libdump.so ./comp add.spv
LD_PRELOAD=$PWD/liboppatch.so ./comp add.spv                        # prints the results of AND
```

- Dump format: records of `u64 address, u64 size, data`, at most 4 MiB per mapping. Mapping order changes between runs, so match mappings by size and content.
- `LD_PRELOAD` needs an absolute path.

### PVR: ISA batch 1 (63 one-operation shaders)

`pvr/isa/*.comp` are the sources, `pvr/isa_codes.txt` has 320 bytes of code per shader from the start of the program, `pvr/isa_results.txt` the outputs. The programs were captured with `pvr/dumpsmall.c` (mappings up to 64 KiB).

- The integer operation starts at byte 60 for most shaders. Float ones first convert x and differ earlier (from byte 45).
- First byte of the operation, as observed: 0x78 and/or/xor/not/constant shifts/bitfieldReverse; 0xf8 variable shifts, bitCount, findMSB; 0x70, 0xb0, 0xf0, 0x90 integer add, mul, mad, min, max, select. Meaning of the bits not decoded.
- `x+K` and `x-K` have identical code: the compiler negates the constant in the constant block.
- Constant shifts by 1,2,3,4,7,8,15,16,31 differ in six bits only, the same six for shl and shr: 13, 17, 29, 34, 35, 39 of the 8 operation bytes (little endian). They are not a plain, inverted or XOR-linear copy of the shift amount, so they probably select a built-in constant from a table. Small constants in additions look alike.
- Mesa's Rogue group header (`I_IGRP_HDR`: `da` in byte 0 bits 7:4, `length` bits 3:0) does not obviously fit these bytes. The core is probably not Rogue-compatible, so Mesa's encoder cannot be reused as it is. Not tested exhaustively.
- The driver has `VK_KHR_pipeline_binary` and no `pipeline_executable_properties`: no vendor disassembly.
- Next: all 32 shift amounts and constants 0-255 to recover the constant table; register fields through longer expressions; then group length and end markers.

### PVR: ISA batch 2 (391 shaders: shifts 0-31, additions 0-255, some and/mul/sub)

Files: `pvr/tools/gen2.py` (generator), `pvr/isa_codes2.txt.gz` (code), `pvr/tools/ana2.py` (checks; its "held-out" line compares different bit lists and always prints 0, ignore it). All 391 captured, all GPU results correct.

- **Operation and operand separate cleanly.** The XOR of the 8 operation bytes of shl N and shr N is the same for every N with the common form. Learned from one shift, it predicts all 8 bytes of the other 28, whichever reference is used (1, 7 or 31).
- **Operand selector for the shift amount:** bits 13, 17, 29, 34, 35, 39, 48 (seven, batch 1 had missed 48), distinct for all 29 shifts. It is not an XOR-linear function of the amount (best fit 22/29 per bit), so a table is needed. Print it with `ana2.py`.
- Exceptions: shift 0 disappears; 20 and 25 use another form; asr is longer than the 8-byte form.
- **Additions:** constants up to 4, 7 and 8 have an 8-byte form with the constant in the instruction. Others take 12 or 16 bytes, probably because two built-in constants are combined. 94 of the 256 share `704c906010009081`, which reads the constant block.
- Next: register fields (shaders with many live values), group length and end markers, then a program assembled by us.

### PVR: ISA batch 3 (224 shaders, register fields): done 2026-12-16 on the Mac

`sh pvr/batch3.sh` does everything (about 50 s). All 224 compiled and captured, no FAIL lines. The RESULT values mean nothing here: several invocations write the same slots. Code in `pvr/isa_codes3.txt.gz`; `pvr/tools/ana3.py` prints the fields and the checks.

- **The old way of finding the program was wrong for these shaders.** `f04200500d` also starts constant driver programs, so the first version of `ana3.py` compared the same driver code 224 times. The shader is at 0x3280 of a 16 KiB mapping and starts `5b46830e02080080`.
- Every program is one common body (eight 12-byte multiply groups) with the tested operation inserted between two groups: 224 of 224. The compiler moves the operation, so compare the insertion, not fixed offsets.
- **Register fields** (bit in the operation, little endian, least significant first; the value is i+1 for ri, so r0 = 1 ... r7 = 8):

| Operation | Size | First field | Second field |
|---|---|---|---|
| shl, and | 8 bytes | 25, 36, 44, 47 | 13, 17, 34, 29 |
| mul | 12 bytes | 42, 61, 57 | 6, 16, 17, 36 |
| sub | 12 bytes | 15, 38, 37 | 6, 16, 17, 36 |

- **Check:** from one program per operation, these fields predict all the others byte for byte (shl 56/56, and 50/50, mul 56/56, sub 56/56). This is prediction of vendor code; we have not yet run a program with registers we chose.
- and, mul and sub put the lower register in the first field. So bit 3 of that field was never seen for and, mul and sub (47 for and is assumed from shl). sub picks the negated source with bits 84 and 85 (84: first field, 85: second).
- `and` has a 4-byte form for small register numbers, seen for (r0,r1), (r0,r2), (r0,r7). It has bit 31 set where the 8-byte form has it clear: possibly a "no more bytes" flag, not checked elsewhere.
- Batch 2's shift-amount selector (13, 17, 29, 34, 35, 39, 48) contains the whole second register field, so constants and registers share that field. 35, 39 and 48 would then be more index bits or the register/constant choice; not separated.
- Not known: the destination register field, registers above 8.

### PVR: group length and end of program (2026-12-17, from the batch 3 dumps)

`pvr/tools/ana4.py` prints all of this.

- **Group length is solved.** Code is 32-bit little-endian words; bit 31 set marks the last word of a group. Groups are 1 to 4 words. There is no need for a length in the first word (0x78 groups have 1, 2 or 3 words).
  - The inserted operation of batch 3 is exactly one group in 224 of 224 programs (the next best bit gives 168).
  - All 174 distinct code blocks in the dumps (168 from our shaders, 6 from the driver) end exactly at a group end. With the five other bits tried, none do.
- **End of program:** the last group is `1c070080` in the driver's 6 blocks (and in the batch 1 and 2 shaders), and `1c030080`, always after `1c0b0080`, in the batch 3 shaders. What the differing bits (8-11) mean is not known.
- Blocks that start with `f0420050 0dadd001` have two parts, each closed by `1c070080`; the second starts `f0420050 0da5d001`. Batch 3 shaders start `5b46830e` and have one part.
- **Branches, not solved:** other `1c` groups look like branches (some hold small negative values in bits 14-30). No offset position and base put all 30 targets on a group start (best 23 of 30).
- The "no more bytes" guess for the 4-byte `and` in batch 3 is this same bit 31.

### PVR: our own programs run on the GPU (2026-12-17)

`pvr/asmrun.c` (built to `pvr/build/asmrun`) and `pvr/tools/asm.py` replace the machine code of a batch 3 shader just before submit and check the results of all 32 invocations. Our groups go before the eight multiplies, where r0-r7 are live. Tests: `test_asm1.py`, `test_asm2.py`, `test_asm3.py`, `test_dst1.py` to `test_dst4.py`, `test_dep.py`; vendor chains: `gen5.py` (compile and dump on the phone), `ana5.py` (print groups).

Measured:
- Register numbers 1-8 really are r0-r7. Register 0 is t, and all four operations (sub, mul, shl, and) as we encode them write t. sub, mul, shl and and with register pairs of our choice gave right results.
- All 32 two-operation chains that read register 0 in either field were right.
- A program shorter than the shader's original one does not run (nothing is written); equal or longer works. The word at 0x3780 and at 0x3880 of the same mapping follows the code length: 168 bytes `c9240900`, 164 `c8240900`, 160 `c7240900`. Patching it was not tried.
- Plain chains of 3 or more operations writing t are wrong. In 20 runs of `test_asm3.py` (19 tests per run, all 20 runs complete): every test OK 20 of 20, except rand4_plain_model, OK 6, WRONG 14. The "_plain_model" tests predict the wrong result with the model "group n sees register 0 as written by group n-2" (group 2 sees group 1); the "_doubled" tests write each operation after the first twice and expect the right result.
- **Destination bits: 4, 9, 43** (sub, single op). With none of them set the result goes to t; with any of them set it goes to neither t nor any of r0-r7 (`test_dst1.py`). Bit 45 alone leaves it in t.
- **Reading that register (call it D):** second field 0 plus bits 7 and 24 (sub and mul). sub r3-r4 into D, then sub reading D gave (r3-r4)-r2 (`test_dst4.py`; with 7 and 24 set, 18, 29 and 45 extra still worked, 40 or 29+45 did not). Reading D with first-field bank bits did not work. D as the destination with plain register numbers 1-15 read by `and` found nothing.
- D has the same problem as t: sub, sub, sub through D gave the result where the third reads the first one's value.
- **Bit 45 in every group fixes it.** 14 random sub/mul chains of 3-8 operations (81 operations, 43 mul), each reading D in the second field and writing D (the last writes t): with bit 45 in all groups 280 of 280 right (20 runs); without it 42 of 42 wrong (3 runs). Bit 45 only on one of four groups, or only on the last two, was still wrong. In a two-operation chain bit 45 on either or both is harmless.
- Bit 45 does not fix chains through t: the 14 test_asm2 chains (with shl/and) with 45 on sub/mul only or on all groups: 2 and 1 of 14 right.
- Vendor groups (via `ana5.py`) all carry bit 45 in dependent sub chains; for ((r3-r4)-r6)-r7: `504e9310 60289001 980a2c84` ... `90ce9431 00299001 980a1c84` / `804c9011 c0219001 980a1c84`. The vendor pair run in our shader reads an address-like register (0x36f000 + 4 x invocation) where it had r6, so vendor register numbers differ from ours.

Inferred, not shown: bit 45 is a wait or ordering flag rather than a register bit (it changes no result in a single op or a pair). Why it must be in every group, and whether some subset is enough, is not known. Bits 18, 29, 39, 40 in vendor groups look like extensions of the first source field (other registers); not tested. How shl and and read or write D is not known. The workaround of doubling each operation for chains through t was right in 5 of 5 chains over 3 runs and in 20 of 20 runs above; not shown to be guaranteed.

### PVR: submitting without the vendor libraries, preparation (2026-12-17)

Capture only; nothing was sent to the kernel by our own code. iOS was running.

- `pvr/fulllog.c` (LD_PRELOAD, passive): every open of /dev, ioctl (bridge input and output in full, plus 256 bytes behind each user pointer), mmap, munmap, close, poll; dumps renderD mappings at submit 137.4. It does not see the close of the fence fd. `pvr/fill3.c` = `fill.c` plus a full teardown.
- 6 runs of fill3 (3 x 0x11223344/4096/0, then other value, 8192 bytes, offset 4096): 639 events each, all ioctls returned 0, every PVRSRV error 0. Raw logs: scratchpad `pvrsubmit/` (not in the repository).
- Headers: TI `ti-img-rogue-driver`, branch `linuxws/wrynose/k6.18/26.1.6967606` (same build as the phone), `generated/volcanic/*/common_*_bridge.h`. Shallow clone, about 5 MB (git.ti.com ignored the blob filter). `pvr/tools/bridgedec.py HEADERS LOG` decodes a capture; all 40+ group.function pairs match the header sizes (the only differences are calls with an empty input, sent with in_size 0).
- Groups: 1 SRVCORE, 2 SYNC, 6 MM, 129 RGXCMP, 130 RGXTA3D, 137 RGXTQ2. The PVRSRV error is a field of each output; its place depends on the call (first for 137.4, after the handles for most others).
- 137.4 = RGXTDMSubmitTransfer2 (measured by name and size). Output = error, then a sync file fd (the fence), which the vendor polls.

Minimal calls for one fill (what `pvr/rawfill.c` does):

| Stage | Call | Input from |
|---|---|---|
| connect | DRM_IOCTL_VERSION | check 0x1a.1.6967606 |
| connect | 1.0 Connect | constants; checks BVNC 0x470002099004bc |
| connect | 1.10 AlignmentCheck | 36-word table, copied |
| alloc | 6.9 DevmemIntCtxCreate | - (gives ctx, privdata) |
| alloc | 6.25 HeapCfgHeapDetails (index 1) | check base 0x8000000000, reserved 0x20000 |
| alloc | 6.11 DevmemIntHeapCreate (config 0, index 1) | ctx |
| alloc | 3 x 6.8 PhysmemNewRamBackedPMR + 6.16 ReserveRangeAndMapPMR, mmap at hPMR << 12 | heap |
| submit | open /dev/pvr_sync + rename ioctl (timeline) | - |
| submit | 137.0 TDMCreateTransferContext | privdata |
| submit | 137.4 TDMSubmitTransfer2 | transfer ctx, timeline fd, 56-byte FW command |
| submit | poll(fence fd, 2 s), close | 137.4 output |
| free | 137.1, 6.17, 6.7 (each buffer), 6.12, 6.10, 1.1 | handles |

Buffers, at the vendor's own GPU addresses (the same in all 6 runs): 0x8000022000 (4 KiB, flags 0x80000033, its address is in the FW command, purpose unknown), 0x8000470000 (128 KiB, control stream), 0x800036f000 (destination; vendor 1 MiB via 6.31+6.33, ours 64 KiB via 6.8+6.16).

Measured:
- Handles and GPU addresses were identical in all 6 runs; only user pointers and the PID change. Value, size and offset change no bridge field and no FW command byte.
- FW command (56 bytes): +0x08 = 0x8000022000, +0x18 = 0x8000470000 (control stream).
- Control stream is 0x6c bytes. Only +0x58 (value), +0x34 (destination low bits) and +0x0c/+0x24/+0x54 change. 4 KiB gives 0x1f there, 8 KiB 0x3f (rows - 1 with 128-byte rows); the earlier "128 pixels x 4 bytes" note holds for 64 KiB and up, so row width depends on size. +0x10/+0x18/+0x30/+0x50 stay 0x1f (maybe width - 1, inferred).
- Not needed by the kernel for this, as far as the headers show: info page (1.15), event objects, sync prim blocks (2.x), 137.5 shared memory, render and compute contexts. Not tested.

Inferred or unexplained (marked CAPTURE in rawfill.c): connect build options 0x80020010 and flags 0x20; the alignment table; 137.0 priority 1, flags 4, CCB size 0x10; 137.4 job reference 1 and PDump flags 0x40000000; FW command words +0x10 (0x20, 0x20) and +0x20.. (0x100c0001, 0x000100a0, 0x00010080); 22 of 27 control stream words (+0x38 low byte 0x80 is probably address bits 32-39); what the 4 KiB buffer at 0x8000022000 is for.

First run (iOS shut down, run by the coordinator): `--connect` and `--alloc` OK. `--submit 0xC0DE1234`: every call OK, fence signalled within 2 s, RESULT words=0, nothing written outside. Phone stayed up.
- The cause was not the cache mode: destination flags 0x80000033 gave the same result.

**It works now (2026-12-17): a fill submitted by our own program, without the vendor libraries.** 4096 bytes at offset 0, nothing written outside. 16 submits in all, no GPU reset, phone stayed up.

- **What was missing:** two buffers that the vendor fills before any submit, at fixed GPU addresses: `0xe000210000` (0x2a000 bytes, USC code heap) and `0xda00010000` (0x9000 bytes, PDS heap). Probably the shader and its setup program for the fill (inferred).
- **Proof:** all 19 vendor buffers: 6 of 6 right (6 values). Only those two: 1 of 1 right. Only the first, only the second, or the five earliest buffers: 0 words each. The exact pair was run once; repeat it.
- **A missing buffer gives no error:** the fence signals OK, DevmemGetFaultAddress says no fault recorded (error 271 = RESOURCE_UNAVAILABLE), and nothing is written. So "fence OK" proves nothing; always check the memory.
- The buffer at 0x8000022000 gets `0x00130002` from every job, also in the vendor's own fills and in our fills that wrote nothing: a status word, not a success sign.
- `pvr/vadump.c` (LD_PRELOAD with fill3, `VADUMP=va.bin`) saves the prepared buffers; `rawfill` loads `va.bin` from its folder. It contains vendor shader code, so it is not in the repository. `rawfill.c` is the version with MASK.
- **Still vendor-made:** those two buffers' contents and 22 of 27 command words. We did the kernel calls, memory and submit ourselves.

Risks per stage:
- `--connect`: low. Same calls the vendor makes first; stops if the version, BVNC or alignment differ.
- `--alloc`: low to medium. Only memory calls; a wrong flag gives an error, not a GPU job. Destination flags 0x80000333 are ours, not the vendor's.
- `--submit`: high (16 runs so far without trouble). A wrong word can fault the GPU, hang the firmware or reset the GPU (iDroid would crash, the phone could reboot). If the fence does not signal in 2 s, rawfill frees nothing and exits, leaving cleanup to the kernel. Only the measured case is built: 4096 bytes at the start of the destination.

### PVR: compute without the vendor libraries, preparation (2026-12-17)

Capture only, through the vendor Vulkan driver; nothing was sent to the kernel by our own code. iOS was running. Phone folder removed afterwards.

- `pvr/capcomp.c` = asmrun.c without the patch: `capcomp SHADER.spv [GROUPS [OFFSET [PAD]]]`. `fulllog.c` and `vadump.c` now also dump at 129.8 (KickCDM); `fulllog.c` strips the pointer tag (top byte 0xb4), which had hidden the FW command; `vadump.c` prints `NOREAD` lines for buffers that are not CPU-readable.
- 7 runs: sub_3_4 twice, mul_3_4, 2 and 5 workgroups, buffer offset 256, a 64 KiB buffer allocated first. All 1024 words right in all 7 (checked with the sub/mul model). Raw logs and dumps: scratchpad `pvrcompute/` (va.bin for rawcompute = `pvrcompute/va_compute.bin`; vendor code, not in the repository).

Measured:
- Calls: 129.0 RGXCreateComputeContext (3 times; the kick uses the first), 129.8 RGXKickCDM, poll on the returned fence. KickCDM input: ctx, FW command (0x78 bytes), fence name, timeline fd, update count 0, sync PMR count 0, job ref 1, NumOfWorkgroups and NumOfWorkitems both 0. Output: error, fence fd, internal job ref.
- The FW command and the context data (0x78 bytes each) were byte-identical in all 7 runs. The workgroup count is only in the control stream.
- Handles and GPU addresses again the same in every run. The 64 KiB extra allocation did not move the storage buffer (still 0x800036f000), so "buffer address" was not varied.
- Pointer chain, with GPU addresses:
  - FW command +0x18 -> control stream 0x8000371000 (0xa0 bytes, 21 non-zero words); +0x20 -> 0x8000056000 (flags 0x3) and +0x30 -> 0x8000023000 (0x303): both GPU-only, contents never seen.
  - Stream +0x24 = 0x1d780 -> PDS data 0xda0001d780; +0x28 = 0x1d700 -> PDS code 0xda0001d700 (`dcb40002 f4001002 f0001b01 f8003012 d2800000`). Stream values are PDS heap offsets (heap base 0xda00000000).
  - PDS data +0x10 = 0x000924a0 = (0xe000249280 - 0xe000000000) >> 2: the shader, at 0x3280 of the 16 KiB buffer 0xe000246000. PDS data +0x00 = 0x000924c9 = address of the last code word >> 2. **This is the "0x3780 word"**: it is at 0x3780 (and a copy at 0x3880) of the 16 KiB *PDS* buffer 0xda0001a000, not of the shader buffer. It fits all 3 lengths seen before (168, 164, 160 bytes).
  - Stream +0x04 = 0x1f002 -> PDS data 0xda0001f000 = {0x8000391000, 0x8000020c00}. 0x8000391000 holds the shader's multiply constants (0x1023, 0x1045 ... 0x10ef = 4131 ... 4335). 0x8000020c00 is the buffer descriptor: address 0x800036f000, size 0x1000; with offset 256 the address became 0x800036f100 (the only change).
  - **Stream +0x2c = workgroups - 1** (0, 1, 4 for 1, 2, 5).
  - Context data words (0x10330, 0x10301, 0x103b0 ...) look like offsets in PDS buffer 0xda00010000 (inferred).
- Changing the operation changed only 3 words of the shader buffer (0xe000246000 + 0x32c8..0x32d0).
- Not CPU-readable (from vadump): 23 buffers, mostly 0x19000-byte ones at 0x8000024000.., 0xfa00000000-0xfa40042000, 0xeb00000000, plus the two above.

Smallest set (inferred, not run): rawfill's calls (connect, context, all 16 heaps, 6.8 + 6.16) + 129.0 + 129.8 + poll + 129.1. Buffers: stream, dst, the two GPU-only ones (ours, zeroed), and from va.bin indexes 4, 8, 12, 14, 16, 17, 22, 23 (mask 0xe35110), the ones the chain reaches. Differences from rawfill: a compute context with 120 bytes of context data instead of a transfer context; KickCDM instead of 137.4; the stream is in va.bin's place, not ours to make; more vendor buffers; the destination is 8 KiB because the stream starts right after it.

Still copied, not explained: context data, 26 of 30 FW command words (0x000d8c00, 0x20 x3, 0x01402083, the 1 at +0x54), 17 of 21 stream words, all PDS programs, the descriptor and constants layout.

`pvr/rawcompute.c` (built with -Wall -Wextra -Werror, **not run**): rawfill's stages and structure; `--submit [MASK [CODE EXPECT]]`; va.bin with mask (default all); CODE = asm.py's 256 bytes, written at 0xe000249280 with the PDS end word recomputed (only after checking that va.bin is the sub_3_4 capture); checks all 1024 words, stops at the first error, 2 s timeout, frees nothing after a timeout.

Run plan (iOS shut down, check libikernel 0 first), 3 submits if all goes well:
1. `--connect`, `--alloc` (no submit).
2. `--submit` (all buffers, vendor code): expect 1024 right. If 0 words: stop and compare with the vendor buffers that were left out (NOREAD list), do not retry blindly.
3. `--submit 0xe35110`: the traced subset.
4. `--submit 0xe35110 CODE EXPECT` with a test_asm1 program of the same length as sub_3_4 (end word unchanged), then one shorter one to test the end word.

Risks: high for every submit, as with the fill. Not seen before in our own submits: a compute context (its context-switch PDS addresses must be in va.bin index 8), two GPU-only buffers we fill with zeros where the vendor's contents are unknown, and the end-word formula (wrong value = code runs past its end).

### PVR: our own compute programs without the vendor libraries (2026-12-17)

Run with iOS shut down, `pvr/rawcompute.c`, 15 submits, no GPU reset, phone stayed up. Every run checks all 1024 words.

| Program | va.bin mask | Right |
|---|---|---|
| vendor code (sub_3_4) | all | 1 of 1 |
| ours, same length (sub r5-r2) | all | 1 of 1 |
| ours, shorter (shl 164 bytes, 4-byte and 160 bytes) | all | 2 of 2 |
| ours, longer (dependent sub/mul chains of 3 and 5 operations, 192 and 216 bytes) | all | 2 of 2 |
| ours, 5-operation chain | 0xe3fb10 | 5 of 5 |
| any | 0xe35110, 0xe35150, 0xe3511f | 0 of 3 (nothing written) |
| ours, 5-operation chain | 0xe37110 | 0 of 1 |

- **The end word is confirmed:** PDS data +0x00 = address of the last code word >> 2. With it set, programs shorter than the original run too.
- Needed beyond the traced buffers: at least one of indexes 9, 11, 13, 15. Index 13 alone is not enough.
- Again, a missing buffer gives a signalled fence and no fault; only the memory shows it.
- `pvr/tools/mkraw.py DIR` writes the programs and expected words. va.bin comes from `vadump.c` with `capcomp sub_3_4.spv`.
- Ours: kernel calls, memory, submit, the tested operations. Still the vendor's: the code around them (loads, multiplies, stores, start and end groups), the PDS programs and other prepared buffers, most words of the stream and FW command.
- `pvr/tools/dis.py` (disassembler, `--test`) and `pvr/ISA-NOTES.md`: what is decoded so far; loads, stores, floats, branches and the start/end groups are not.

### PVR: our own triangle (2026-12-17)

`pvr/rawtri.c` draws one triangle (32x32) without the vendor libraries: 6 runs, 6 times all 1024 pixels right, also with another colour and position.
No GPU reset, phone stayed up. Shaders, PDS programs, control stream and commands are still captured vendor bytes (`tri.cmd`, `tri_va.bin`, made by
`pvr/tools/mktri.py`; not in the repository). Details and the command words known so far: `pvr/GFX-NOTES.md`.
Captures and vendor dumps: `/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17` on the Mac.

### PVR: our changes to the pixel shader (2026-12-17)

`rawtri --patch` changes the fragment shader before the render: 6 of 6 runs as predicted (channels exchanged, copied, two of them halved). Table in
`pvr/GFX-NOTES.md`. 12 vendor-compiled variants are captured for decoding float add and multiply.

### Target: a direct Metal driver (the user's decision, 2026-12-17)

The driver is to take Metal directly (iDroid's iOS side) to PowerVR commands, without Vulkan or metal2vulkan in between. Not a Vulkan driver first.
The GPU work so far (instructions, launch programs, commands, submits) is needed either way. Design and milestones: `METAL-DESIGN.md`.

### PVR: START HERE (next steps)

Waiting phone runs, in order, with risk and stop rules: `PHONE-RUNS.md`.

Done: register fields, group length, end of program, own sub/mul chains (bit 45), fill, compute and a triangle without the vendor libraries, our own
operations of any length in compute; load/store count and stride on the GPU (`pvr/ISA-NOTES.md`); PDS data, descriptor and stream rebuilt byte
for byte offline (`pvr/tools/pds.py`, `pvr/PDS-NOTES.md`, run on the GPU: 7 of 7).
Target size: `pvr/tools/mksize.py` makes the 64x64 inputs from the 32x32 ones (equal to the capture in every word that can be checked; a fit to
those two sizes; 64x64 drawn by our own submit, 4032 of 4032 checked pixels right). Any size, linear and BGRA8 targets are decoded from 16
captures (`pvr/TARGET-NOTES.md` 6; not run as our own yet, the first linear render is prepared there).
Vertex side: PDS programs and the draw stream are rebuilt from fields, 16 of 16 held-out captures byte for byte (`pvr/tools/vtx.py`, `pvr/VERTEX-NOTES.md`);
the vertex-buffer draw matches 4 more captures. Output groups: source bits partly decoded, the output slot is not (`pvr/VERTEX-NOTES.md` 7, 8).
Rust: `smelt/` (crate `smelt-kmd`) is the kernel interface layer; its `tri` example sends the same packets as `rawtri --dry --kick` (330 of 330) and
draws on the phone (2 of 2, every pixel right). Use the nightly-2026-11-03 toolchain by path and `cargo --offline` (see `smelt/README.md`).
`smelt/smelt-cmd` builds the render commands from named fields (91 of 239 non-zero words understood, the rest named unknowns or input); its `draw` example
equals `tri` at the defaults and adds N triangles and 64x64: 3 of 3 pictures right on the phone (default, 3 triangles, 64x64).
Fragment float ALU: mul, add, fma, min, max, negate and seven constants are decoded, and pixels follow one f16 rounding (180 of 180 bytes);
`pvr/ISA-FRAG-NOTES.md` 3. Patched into our render they give the predicted pixel, 6 of 6.
`smelt/smelt-compute` builds compute jobs from named fields (equal to `pds.py` and to run 7's packets; its `compute` example ran right on the phone, 1024 of 1024 words).
iDroid side: `platform/` has `PvrPlatform` (reims-vgpu's `Platform` trait, 245 methods, about 40 needed for M4). Core's real decoder drives it
in a test with metaltri's first pass; nothing reaches the GPU yet, the missing pieces are listed in order in `platform/README.md`.
`draw` also builds linear, BGRA8, non-square, 128 and 256 targets from the 32x32 input (equal to the vendor captures word for word): 8 of 8 pictures
right on the phone, linear targets also read directly by the CPU.
Vendor pieces left in the render: `pvr/GFXOWN-NOTES.md` (12 of 31 buffers are reached by the render, run plan to drop the rest).
Compiler: `compiler/` takes AIR to GPU code for straight-line fragment shaders of one uniform colour (28 of 31 programs identical to the vendor's) and
for integer kernels in the batch 3 shell; varyings, temps, branches, textures are refused (`compiler/README.md`). Its first 8 programs ran on the phone
(2026-12-17): 8 of 8 right (4 fragment, 4 compute). Vendor leftovers: the render is right with 890 of
13940 non-zero words left (`gfxown/w3`, GFXOWN-NOTES fifth batch); heap pages 0xda00000000 and 0xe000000000 are needed.
Guest memory without a copy: `pvr/MEMSHARE-NOTES.md`, works on the phone (2026-12-17): wrap a memfd with 22.0,
invalidate with 13.1 before the CPU reads.
M0 (which Metal calls iOS uses): reims-vgpu's own recorder does it, no new APK; procedure and analysis script in `M0-NOTES.md`, recorded 2026-12-17, results in section 6: one shader pair is 67 % of the UI draws.
The recording holds Apple shaders and screen contents: keep it outside every repository.

Next:
1. Loads and stores: the store data register is bits 25-26 (35 of 35 on vendor code, not run on the GPU; higher bits unknown), the load destination (bits 61-63) is measured for two values only. Two safe runs are planned
   (end of `pvr/ISA-NOTES.md`). Do not change store bits 52-56: such stores wrote nothing into the buffer, reason unknown.
2. Compute with our own PDS programs, descriptor, constants and stream blocks: WORKS (7 of 7, `pvr/PDS-NOTES.md` 9). Left from the vendor: the context
   programs (buffer 8) and the template code in chain5.
3. Drawing: other sizes, more triangles, then our own shader code in `rawtri`; a colour target that is not compressed.
4. Integer add, sub, mul and mad fields are known from 150 captures (`pvr/ISA-ALU-NOTES.md` batch 4); add, sub, mul and a*b+c into R5-R8 run as our own code on the GPU, 8 of 8 (`pvr/ALUOWN-NOTES.md`). (Field decoding: pre-registered method 0 of 39, after fixes 7-9 of 39: float groups and constants of compute programs are still not decoded, see ISA-FRAG-NOTES for the fragment ones). shl/and chains and the unknown bits 18, 19, 29, 39, 40; add, or, xor, floats, branches.

Before any raw submit: check that `adb shell 'ps -A -o NAME | grep -c ^libikernel'` gives 0. **Ask the user to shut iOS down first.**

The user writes Turkish; answer in plain Turkish.

## Vendor bytes in history (must be handled before the repository goes public)
- Commit ad0bbc1 (2026-12-17, `pvr/tools/attach.py`, `OTHER_EOT`) contains a 32-word vendor end-of-tile USC program.
  Removed again in a later commit (now loaded from a capture at run time with `--wide`); history not rewritten.
- Commits bced266, 5fe08be (and the follow-up fixes in between) put `chain_program(13)` into `compiler/src/sample.rs`:
  93 groups of one vendor capture (chaind13) as per-role templates. Removed again (2026-12-17); a local copy is kept
  outside the repo. Also `pvr/tools/chain_emit.py` (same templates, from fff17f4 on) holds them: remove or rewrite
  before going public. History not rewritten.
