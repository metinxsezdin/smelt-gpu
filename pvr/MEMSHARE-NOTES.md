# Sharing guest memory with the GPU (no copy)

Status 2026-12-17: written offline, then runs 1-4 were done on the phone; **section 6 has the results and overrides the [unknown]s above it.** Evidence tags: **[src]** = a header
line in the TI sources, **[cap]** = vendor captures, **[idroid]** = iDroid source, **[unknown]** = not settled by
anything we have offline.

Sources: TI `ti-img-rogue-driver`, branch `linuxws/wrynose/k6.18/26.1.6967606` (scratchpad `src/ti`, `.git/HEAD`).
That is **the same DDK as the phone (26.1.6967606)**. Only headers and generated bridge headers are present (plus
`devicemem_server.c`). The server-side `physmem_extmem*.c`, `physmem_dmabuf.c`, `srvcore.c` and `cache_km.c` are
**not** present, so the server checks listed below are not proven.

## 1. Candidates

Bridge ioctl: `0xc0206440`, `struct pvr_cmd {group, func, in, out, in_size, out_size}` (smelt-kmd `abi.rs`).

| # | Way | Call | In / out (packed) | Built in phone kernel? |
|---|-----|------|-------------------|------------------------|
| A | Wrap the host's own mapping of the guest memfd | **22.0 PhysmemWrapExtMem** | in `{u64 cpu_va, u64 flags, u64 size}` = 24; out `{u64 hPMR, u32 err}` = 12 [src `common_mmextmem_bridge.h`] | **[unknown]**. The group exists only `#if defined(SUPPORT_WRAP_EXTMEM)` [src `pvr_bridge.h:62,337`]. No vendor capture uses group 22 [cap: groups seen in tri/ cap2..4 are 1, 2, 6, 129, 130, 137 only]. |
| B | Import a dma-buf | **11.0 PhysmemImportDmaBuf** | in `{u64 flags, u64 name_ptr, i32 fd, u32 name_size}` = 24; out `{u64 align, u64 size, u64 hPMR, u32 err}` = 28 | Group 11 is compiled `#if defined(__linux__)` [src `pvr_bridge.h`, the `common_dmabuf_bridge.h` include] so it is in every Linux build. Not in our captures (the vendor test apps never import). Android gralloc/AHardwareBuffer on this GPU must use it: inference, not proof. |
| C | Driver allocates, exports to ikernel | 6.8 PhysmemNewRamBackedPMR (used today) then **11.1 PhysmemExportDmaBuf** | in `{u64 hPMR}` = 8; out `{u32 err, i32 fd}` = 8 | As B (group 11). |
| C' | Same, no dma-buf: pass the render node fd and mmap at `hPMR << 12` in ikernel | mmap only | offset rule measured (smelt-kmd `transport.rs`) | Works in principle (fd passing shares the connection); fragile: ikernel would hold the GPU connection. Not recommended. |
| D | Secure export between pvrsrv processes | 14.x SMM (`SUPPORT_SECURE_EXPORT`); 6.0/6.5 PMRExportPMR/PMRImportPMR with password (`SUPPORT_INSECURE_EXPORT`) | 6.5 in `{u64 password, u64 size, hExport, u32 log2contig}` | Probably **neither**: our CONNECT sends build options `0x80020010` (bits 5 SECURE_EXPORT and 6 INSECURE_EXPORT clear) [rawtri.c / lib.rs, cap 1.0 `IN=10000280...`] and the kernel accepts it. Whether the kernel checks those bits strictly is in `srvcore.c` [unknown]. Either way it only shares between two pvrsrv connections; ikernel does not speak pvrsrv, so it does not help here. 6.3/6.6 (local import, same process) are in the captures. |
| E | memfd -> dma-buf through `/dev/udmabuf`, then B | `UDMABUF_CREATE` | needs `F_SEAL_SHRINK` on the memfd | [unknown]: kernel config `CONFIG_UDMABUF` and SELinux access for the app domain. Usually not allowed for untrusted apps. |
| F | Allocate the surface RAM from a DMA-BUF heap (`/dev/dma_heap/system`) instead of memfd, then B | `DMA_HEAP_IOCTL_ALLOC` | | [unknown]: SELinux for gpu-host's domain. |

Rules common to all, as far as the headers show:
- Page size 4 KiB: every captured PMR uses `log2_page 12` and mmap offset `hPMR << 12` [cap]. Wrapped and imported
  ranges must start and end on a 4 KiB boundary (Smelt refuses otherwise before any call). Whether the phone kernel
  runs 16 KiB pages: [unknown], the captures say 4 KiB for the PMR layer.
- GPU address: the PMR is then mapped like ours with 6.16 DEVMEMINTRESERVERANGEANDMAPPMR (mapping flags = alloc flags
  & `0x7fff_bfff`, as captured), so all heap and alignment rules of `mem.rs` apply.
- Flags [src `pvrsrv_memallocflags.h`]: GPU_READABLE bit 0, GPU_WRITEABLE bit 1, CPU_READABLE bit 4, CPU_WRITEABLE
  bit 5; GPU cache mode bits 8-10 (UNCACHED 1<<8, CACHE_COHERENT 2<<8, CACHE_INCOHERENT 3<<8); CPU cache mode bits
  11-13 (UNCACHED_WC 0, CACHE_COHERENT 2<<11, CACHE_INCOHERENT 3<<11, CACHED 7<<11).
- For A, the DDK wraps with a long-term pin of the user pages (memfd/shmem pages can be pinned; `MAP_NORESERVE`
  holes are faulted in, i.e. allocated, by the pin). That is from knowledge of other DDK drops, not from a file
  here: [unknown] for 26.1.
- SELinux: everything goes through `/dev/dri/renderD128`, which gpu-host already opens; A, B, C need nothing more.
  E and F need other device nodes [unknown].

## 2. What the guest's memory is today [idroid]

All of it is **shmem (memfd) or plain files, never dma-buf / AHardwareBuffer**:
- Shared `MTLBuffer`s live in **the region**: a memfd that `libreims_vgpu` creates inside gpu-host and maps there;
  gpu-host finds its fd by inode (`gpu/host/gpu-host.cpp:854-880`) and passes it to ikernel (`pass_fd = region_fd_`,
  line 548), which maps the process's blocks `MAP_SHARED`. Smelt's `BUFFER_OVER_HOST_MEMORY` path sees those spans
  (`platform/README.md:75`).
- IOSurfaces in surface RAM: memfd **`idroid-surfaces`** made by gpu-host (`gpu-host.cpp:364-367`, `MAP_SHARED |
  MAP_NORESERVE`, default 1024 MiB, guest physical base `0x1_0000_0000`), passed to ikernel (line 622), mapped by
  ikernel per surface (`kernel/iosurface.cpp:517`, `kernel/gpu.cpp:961 surface_ram`).
- IOSurfaces without surface RAM (`--surface-ram 0` or failure): regular files under `path::shm_dir()`
  (`kernel/iosurface.cpp:522-526`); these are copied today.
- ikernel's own arenas: memfds `ikernel-shared` (`kernel/shm.cpp:296`) and `ikernel-twice` (`kernel/vm.cpp:682`).

So gpu-host (where Smelt runs) **already has a CPU mapping of every byte the GPU would need** (region and surface
RAM). That is exactly what A wants.

## 3. Recommendation

1. **A first: wrap gpu-host's existing mappings** (22.0). Zero changes to iDroid, covers both region buffers and
   IOSurfaces, one PMR per region block / surface (or one per 2 MiB chunk of surface RAM, mapped once). Cost: one pin
   per wrap (pages faulted in), page-table entries; unpin on drop. Works only if `SUPPORT_WRAP_EXTMEM` is built.
2. If group 22 is absent: **C for memory iDroid owns** (surface RAM). gpu-host allocates it with 6.8 (Smelt) and
   hands ikernel `export_dmabuf()` instead of the `idroid-surfaces` memfd; ikernel `mmap`s a dma-buf exactly like a
   memfd (MAP_SHARED, offset 0). Change in iDroid: one fd source in `gpu-host.cpp:364`. Region buffers stay where
   `libreims_vgpu` puts them, so they fall back to copying until Smelt replaces the vgpu library's region.
3. **Fallback everywhere: copy.** A staging PMR per buffer (6.8, CPU mapped); CPU `memcpy` from the guest span on
   commit, and back after the fence for buffers the GPU wrote. Cost: 2 copies per frame of every written byte
   (~10 GB/s memcpy: a 1080x2400 BGRA8 surface, 10.4 MB, ~1 ms each way) plus doubled memory. Or a TDM copy, which
   still needs the source to be GPU visible, so it does not avoid A/C.

Cache coherence (applies to A and C):
- Guest and host map shmem/dma-buf pages **write-back cached** on the CPU. Whether the GPU snoops CPU caches on this
  SoC (IO coherency) is [unknown]; do not ask for `CPU_CACHE_COHERENT` until measured.
- Safe default: PMR flags GPU r/w + CPU r/w + `CPU_CACHE_INCOHERENT` (3<<11), and around each GPU job:
  **clean** (13.1 CACHEOPEXEC op 1) the ranges the CPU wrote before the kick; **invalidate** (op 2) the ranges the GPU
  wrote after the fence signals, before the guest is told the command buffer completed. (Op values 1/2/3 are the
  DDK's `PVRSRV_CACHE_OP` convention; the header defining them is not in the scratchpad: [unknown], check on device.)
- Guest-visible ordering: the guest must not touch a buffer between commit and completion (Metal's rule already).
- For C the PMR may be write-combined on the CPU (`CPU_UNCACHED_WC`), then no cache ops are needed but CPU reads of
  render targets become slow; keep cached + ops for surfaces the CPU reads back.

## 4. Smelt code (added, recording transport only)

`smelt/smelt-kmd`:
- `abi.rs`: `InWrapExtMem`, `InImportDmaBuf`, `OutImportDmaBuf`, `OutExportDmaBuf`, `InCacheOpExec` (size-checked);
  calls `WRAP_EXT_MEM` 22.0, `IMPORT_DMABUF` 11.0, `EXPORT_DMABUF` 11.1, `CACHE_OP_EXEC` 13.1 with packet masks.
- `mem.rs`: `unsafe MemContext::wrap_host(place, ptr, size, flags)` (unsafe: the range must stay mapped until the
  buffer drops, or until the `Device` drops if it was poisoned, and must not be Rust-owned memory), `MemContext::import_dmabuf(place, fd, size, flags,
  name)`, `Buffer::export_dmabuf()`, `Buffer::cache_op(CacheOp, cpu, offset, len)`, `Buffer::pmr()`, `Buffer::kernel_size()` (size 11.0 reported). Unaligned
  input is refused before any call; outside buffers have no CPU map of their own and drop as unreserve + unref.
- `transport.rs` (Recorder): answers 11.0 with a 1 MiB, 4 KiB-aligned dma-buf and 11.1 with a fake fd.
- `tests/memshare.rs`: packets and sizes, clean-up order, refusals send nothing, oversize import unrefs its PMR.

Caveat: a call to a group the kernel does not have fails and **poisons** the `Device` (existing rule). Probe 22.0
on its own connection (its own process run).

- `examples/memprobe.rs`: runs 1-5 below, one subcommand per process (built 2026-12-17, not run).

## 5. Phone test plan (not run; at most 6 runs, lowest risk first)

`memprobe [--dry] [--va va.bin] [--flags HEX] [--value HEX] SUB`, from a folder that holds `memprobe` and the fill
`va.bin` (records 6 and 8 are used and checked first). Wrap flags default `0x1833` (GPU r/w, CPU r/w,
CPU_CACHE_INCOHERENT). The fill is `rawfill --submit` unchanged: same buffers and addresses, destination
`0x800036f000`, 4096 bytes (the only measured size); the 64 KiB destination keeps a sentinel outside the fill.
Fences: 5 ms limit, then stop (nothing freed). Any failure poisons every open connection. Exit 0 PASS, 1 FAIL,
2 usage, 3 STALE.

| Run | Command | Calls |
|-----|---------|-------|
| 1 | `./memprobe wrap-anon` | 22.0 (+6.16), unreserve, unref. Prints ioctl ret / errno / eError |
| 2 | `./memprobe dmabuf` | 6.8, 11.1, second connection 11.0, size compare, mmap fd, pattern both ways |
| 3 | `./memprobe wrap-fill` | 22.0 at 0x800036f000, 13.1 op 1, fill, 13.1 op 2, CPU check |
| 4 | `./memprobe wrap-fill-noinv` | as 3 without op 2; exit 3 = stale lines = not IO coherent |
| 5 | `./memprobe dmabuf-ipc` | child forked first; fill into 6.8 buffer, 11.1, fd via SCM_RIGHTS, child mmaps and checks |


1. **Probe 22.0** with a 4 KiB `mmap(MAP_ANONYMOUS)` page: CONNECT, CTX, heap 1, `wrap_host`, exit. Record ioctl
   errno / eError. Tells whether `SUPPORT_WRAP_EXTMEM` is built. (No GPU work.)
2. **Probe 11.1 + 11.0 round trip**: alloc 16 KiB (6.8), `export_dmabuf`, `import_dmabuf` of that fd in a second
   connection, compare reported size; mmap the fd and check the bytes written through the first PMR's CPU map.
3. If 1 passed: wrap 64 KiB of a **memfd** `MAP_SHARED` mapping (as `idroid-surfaces`), then a TDM fill (rawfill
   path) into it; CPU reads the memfd after the fence + cache op 2. Check the fill pattern and that cache ops are
   accepted (op values).
4. Same as 3 without the invalidate, to learn whether the GPU is IO-coherent here (stale lines => not coherent).
5. If 1 failed: TDM fill into a 6.8 buffer exported (11.1), mapped by a second process from the passed fd (ikernel
   model). Check the pattern there.
6. Inside gpu-host: `--surface-ram` with the chosen way (A wrap of `idroid-surfaces`, or C exported dma-buf), run
   `metaltri` to M5 and check the IOSurface contents with no copy in the log.

## 6. Phone results (2026-12-17, iOS off, no fault, no reboot)

| Run | Result |
|---|---|
| wrap-anon | PASS: **22.0 is in this kernel** (ioctl 0, eError 0), 6.16 map ok |
| dmabuf | PASS: 11.1 and 11.0 work, sizes equal (0x4000), bytes right both ways |
| wrap-fill | PASS: GPU fill into a wrapped `MAP_SHARED` memfd, 1024/1024 words after 13.1 op 2, nothing outside; submit 3.4 ms + fence wait 0.5 ms |
| wrap-fill-noinv | STALE: only 32 of 1024 words seen, 992 old |
| dmabuf-ipc | not run: fallback, not needed |

- **[meas]** Way A (wrap gpu-host's own mapping, no iDroid change) works for a memfd of 64 KiB.
- **[meas]** GPU writes do not update or invalidate the CPU's cached lines here: 13.1 op 2 (invalidate) is required before the
  CPU reads. The clean before the job (op 1) is accepted; whether it is needed was not tested.
- Open: cost and limits for large ranges (surface RAM is 1 GiB), `MAP_NORESERVE` holes, and use inside gpu-host.

## 7. The length of an import, and what hung in shadow125 (2026-12-22, offline)

- **6.16 maps a PMR whole or not at all** [src `devicemem_server.c`, `DevmemIntMapPMR`: `PMR_LogicalSize(psPMR) == psReservation->uiLength`, else
  INVALID_PARAMS = 3]. shadow125 mapped 0x52e000 of 0x530000. Every import that worked had equal lengths (memprobe 0x4000; the screen 0x550000 of 0x550000).
  Flags are not the reason: a mapping flag the PMR lacks gives INVALID_FLAGS, and `DevmemValidateFlags` does not look at the cache bits.
  `MemContext::import_dmabuf` now refuses another length before 6.16. To check on the phone, with nothing submitted: `pvr/sh/run_importq.sh`.
- **The job itself had lost the draw's state block** [log, src]. It was at 0x80032c5020, and `ReplayKicker::patch` puts the base's unused readback buffer at
  0x8003001000+0x550000; a session silently left out every page under such a buffer. So the TA read zeros there. All 20 earlier runs with a kick had the
  block below 0x8003000000. That this caused the 63 ms TA is [inf] (a wrong state record gave a 60 ms TA before, shadow58 to 62); a first session would have had the same job.
  Now the buffer goes where the snapshot has nothing (`clear_of`; no word of the job names it), and a page with no place refuses the frame by name
  (`draw::job::lost`). One kind may stay without a place: the scratch draw's replaced vertices under the target, as in shadow120, 122, 124 [log].
  Shadow mode (`render`) has the first correction only: it still skips an overlapped page and submits.
