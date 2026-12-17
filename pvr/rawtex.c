// rawtex: one textured (or blended) render, 32x32 linear RGBA8 target, submitted through the pvrsrvkm bridge without the
// vendor Vulkan libraries. Based on rawtri.c (unchanged). Kernel driver build 26.1.6967606 only (checked first, as rawtri).
// Run only with iOS shut down. New over rawtri (TEXTURE-NOTES 11-13):
//  - the texture-state heap: one 6.31 reservation at 0xf000010000 (size 0x40000000, heap 12) and two 'image_state[?:?]'
//    PMRs (flags 0x1833) mapped with 6.33 at page 0 (0xf000010000: image entries) and page 0x3ffff (0xf04000f000: sampler
//    entries), packets as in the vendor fulllog (k00L_base seq 117-128). Contents from tri_va.bin records with bit 63 set.
//  - other bit-63 records (VkDeviceMemory pages the vendor maps with 6.33: the texture, host buffers) are mapped with 6.16
//    like every other prepared buffer (flags 0x333), as rawtri does for the colour target.
//  - any number of prepared buffers (20..40); a VA overlap check over everything mapped, also in --dry.
//  - no copy job: the target must be the linear one (TARGET-NOTES 6.5); its first 1024 words are the picture.
//  - clean-up after the render in rawtri's order, memory, disconnect; every result printed (TEXTURE-NOTES 13.10). The
//    reservation, its two PMRs, heap 12 and the memory context are left to the disconnect (no guessed 6.34/6.32 packets).
//    Skipped only after a hang.
//
//   rawtex [--dry] --connect | --alloc | --kick [--set FILE] [--guest VA] [--expect ABGR] [--tol N]
//   --guest VA   the prepared buffer at VA (the texture's memory) is guest memory: a MAP_SHARED memfd of this process,
//                filled from tri_va.bin, wrapped with 22.0 PHYSMEMWRAPEXTMEM (flags 0x1833, as memprobe wrap-fill) and mapped
//                with 6.16 at the same VA, so the image entry is unchanged. Cleaned (13.1 op 1) after the fill and --set.
//   --set FILE   "ADDR N OLD1..OLDN NEW1..NEWN" (hex) in any CPU-mapped buffer (prepared or texture-state page); every OLD
//                word is checked before anything is written. Our own words (image/sampler entries, coordinates) go here.
//   --expect W   pixel word inside covered() (rawtri's triangle); others must be the clear word 0xff400000. --tol: per byte.
// Inputs (vendor data, do not commit): ./tri.cmd (as rawtri, TDM part zero), ./tri_va.bin.
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>
#include <time.h>
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1e6 + t.tv_nsec / 1e3; }

#define P __attribute__((packed))
struct pvr_cmd { uint32_t group, func; uint64_t in, out; uint32_t in_size, out_size; };
_Static_assert(sizeof(struct pvr_cmd) == 32, "bridge header");
#define PVR_IOCTL 0xc0206440u      // DRM_IOWR(0x40, 32 bytes), measured
#define DRM_VERSION_IOCTL 0xc0406400u
#define SYNC_RENAME_IOCTL 0x40206441u // PVR_SYNC_IOC_RENAME, 32-byte name, measured on /dev/pvr_sync

#define DDK_BUILD 6967606u
#define DDK_VERSION 0x1a0001u
#define BVNC 0x470002099004bcull
#define VA_IMAGE 0x800036f000ull    // colour target, 32x32 RGBA8, linear (TARGET-NOTES 6.5)
#define VA_SPILL 0x8000123000ull
#define ERROR_RETRY 25u
#define SIZE 32u
#define CLEAR_WORD 0xff400000u
#define TS_BASE 0xf000010000ull     // texture-state reservation (vendor 6.31)
#define TS_SIZE 0x40000000ull
static int slow; static uint32_t expect = 0, tol; static int has_expect; static const char *set_file;
// --map FILE: 32 lines of 32 hex ABGR words, the expected word of every pixel (a full-target draw such as k03L);
// --tol applies per byte. Then covered() is every pixel.
static const char *map_file; static uint32_t emap[1024]; static int has_map;
static uint32_t words_img = 0x800; // 0x400 when a prepared buffer follows the 0x1000-byte target (k03L layout)

struct in_connect { uint32_t build_opts, ddk_build, ddk_version, flags; } P;
struct out_connect { uint64_t bvnc; uint32_t err, caps; uint8_t arch; } P;
struct in_align { uint64_t ptr; uint32_t size; } P;
struct out_err { uint32_t err; } P;
struct in_ctx { uint8_t kernel_ctx; } P;
struct out_ctx { uint64_t ctx, priv; uint32_t err, cacheline; } P;
struct in_hdetail { uint64_t name; uint32_t cfg, idx, namesz; } P;
struct out_hdetail { uint64_t base, len, reserved, name; uint32_t err, mgr_flags, log2page, log2imp, vmra; } P;
struct in_heap { uint64_t ctx; uint32_t cfg, idx; } P;
struct out_handle { uint64_t h; uint32_t err; } P;
struct in_wrap { uint64_t cpu_va, flags, size; } P; // 22.0 (24 in; out handle, error = 12)
_Static_assert(sizeof(struct in_wrap) == 24, "22.0");
struct in_handle { uint64_t h; } P;
struct in_alloc { uint64_t flags, size, maptable, annot; uint32_t annot_len, log2page, nphys, nvirt, pdump, pid; } P;
struct out_alloc { uint64_t out_flags, pmr; uint32_t err; } P;
struct in_map { uint64_t addr, flags, len, heap, pmr; } P;
struct in_tctx { uint64_t robust, priv, fwcmd; int32_t prio; uint32_t flags, fwcmd_size, deadline_ms, ccb_u88; } P;
struct in_submit { uint64_t deadline_us, tctx, sync_flags, upd_off, upd_val, fwcmd, fence_name, sync_pmrs, upd_blocks;
  int32_t check_fence, export_fence, timeline; uint32_t ch1, ch2, upd_count, cmd_size, job_ref, pdump, sync_count; } P;
struct out_submit { uint32_t err; int32_t fence; } P;
struct in_sparse { uint64_t res, pages; uint32_t count; } P;
struct in_fbsc { uint64_t entries, ctx; } P;
struct out_sync { uint64_t block, pmr; uint32_t err, size, fwaddr; } P;
struct in_syncset { uint64_t block; uint32_t index, value; } P;
struct in_rctx { uint64_t robust, priv, frag, framework, geom; int32_t prio; uint32_t flags, frag_size, framework_size, geom_size, max3d_ms, maxta_ms, ccb; } P;
struct in_freelist { uint64_t res, priv, global; uint32_t grow, threshold, init, max; uint8_t check; } P;
struct in_hwrt { uint64_t vheap, mlists, pmstates, tailptrs, out_handles, freelists; uint16_t max_rts; } P;
struct in_render { uint64_t deadline, hwrt, msaa, pr_block, rctx, zs, upd3d_off, upd3d_val, tafence_off, tafence_val, updta_off, updta_val, sync_flags,
  cmd3d, cmdpr, cmdta, name_ta, name_3d, upd3d_blocks, tafence_blocks, updta_blocks, sync_pmrs;
  int32_t check_ta, check_3d, tl_ta, tl_3d; uint32_t size3d, sizepr, n_upd3d, n_tafence, n_updta, job_ref, draws, indices, mrts, pdump,
  pr_off, pr_val, rt_size, n_syncpmr, sizeta; uint8_t abort, kick3d, kickpr, kickta; } P;
struct out_render { uint32_t err; int32_t fence_ta, fence_3d; } P;
_Static_assert(sizeof(struct in_tctx) == 44 && sizeof(struct in_submit) == 112 && sizeof(struct out_submit) == 8, "137");
_Static_assert(sizeof(struct in_sparse) == 20 && sizeof(struct in_fbsc) == 16 && sizeof(struct out_sync) == 28 && sizeof(struct in_syncset) == 16, "6.18 6.21 2.x");
_Static_assert(sizeof(struct in_rctx) == 72 && sizeof(struct in_freelist) == 41 && sizeof(struct in_hwrt) == 50, "130.13 130.12 130.11");
_Static_assert(sizeof(struct in_render) == 256 && sizeof(struct out_render) == 12, "130.10");
_Static_assert(sizeof(struct in_connect) == 16 && sizeof(struct out_connect) == 17, "1.0");
_Static_assert(sizeof(struct in_align) == 12 && sizeof(struct out_ctx) == 24 && sizeof(struct in_hdetail) == 20, "1.10 6.9 6.25");
_Static_assert(sizeof(struct out_hdetail) == 52 && sizeof(struct in_heap) == 16 && sizeof(struct out_handle) == 12, "6.25 6.11");
_Static_assert(sizeof(struct in_alloc) == 56 && sizeof(struct out_alloc) == 20 && sizeof(struct in_map) == 40, "6.8 6.16");
struct drm_version_s { int32_t major, minor, patch; uint32_t pad; uint64_t name_len, name, date_len, date, desc_len, desc; };
_Static_assert(sizeof(struct drm_version_s) == 64, "drm_version");

static int fd = -1, dry;
static uint64_t dry_handle = 0x100;
static int fail(const char *what, uint32_t err) { fprintf(stderr, "STOP at %s: %u\n", what, err); return -1; }

// One bridge call. err_off: byte offset of eError in the output, from the header.
static int br(const char *name, uint32_t g, uint32_t f, void *in, uint32_t insz, void *out, uint32_t outsz, uint32_t err_off) {
  if (dry) { // print the packet, hand out fake handles
    printf("PKT %u.%u out=%u IN=", g, f, outsz); for (uint32_t i = 0; i < insz; i++) printf("%02x", ((uint8_t *)in)[i]);
    printf("\n"); memset(out, 0, outsz);
    if (g == 6 && f == 8) { uint64_t h = ++dry_handle; memcpy((uint8_t *)out + 8, &h, 8); }
    else if (err_off >= 8) { for (uint32_t i = 0; i + 8 <= err_off; i += 8) { uint64_t h = ++dry_handle; memcpy((uint8_t *)out + i, &h, 8); } }
    return 0;
  }
  struct pvr_cmd c = {g, f, (uint64_t)(uintptr_t)in, (uint64_t)(uintptr_t)out, insz, outsz};
  int r = 0; uint32_t e = 0;
  for (int tries = 0; tries < 200; tries++) { // RETRY only for destroy calls (8-byte input, 4-byte output)
    r = ioctl(fd, PVR_IOCTL, &c);
    if (r) { fprintf(stderr, "STOP at %s (%u.%u): ioctl ret %d errno %d\n", name, g, f, r, errno); return -1; }
    memcpy(&e, (uint8_t *)out + err_off, 4);
    if (e != ERROR_RETRY || insz != 8 || outsz != 4) break;
    usleep(10000);
  }
  if (e) { fprintf(stderr, "STOP at %s (%u.%u): PVRSRV error %u (names: include/pvrsrv_errors.h)\n", name, g, f, e); return -1; }
  if (g == 130 || g == 137 || g == 1) printf("ok %s\n", name);
  return 0;
}

// CAPTURE: client alignment table sent by the vendor (36 words). The kernel compares it with its
// own firmware struct layout, so a mismatch here means the FW interface differs from 26.1.6967606.
static const uint32_t align_checks[36] = {
  0x1b8, 0, 8, 0x1b0, 0x1b4, 0xf30, 8, 0xdb0, 0xde8, 0x448, 8, 0x234, 0x9a0, 0x910, 0x934, 0x958, 0x97c, 0xb0,
  0x10, 0x248, 0x10, 0x78, 8, 0x48, 0, 8, 0x10, 0x18, 0x20, 0x100, 0x50, 0x58, 0x70, 0x10, 0x38, 8};

static int do_connect(void) {
  char name[16] = {0}; struct drm_version_s v = {0}; v.name_len = sizeof name - 1; v.name = (uint64_t)(uintptr_t)name;
  if (dry) { v.major = 0x1a; v.minor = 1; v.patch = (int)DDK_BUILD; v.name_len = 3; }
  else if (ioctl(fd, DRM_VERSION_IOCTL, &v)) return fail("DRM_IOCTL_VERSION", errno);
  printf("drm %d.%d.%d %s\n", v.major, v.minor, v.patch, name);
  if (v.major != 0x1a || v.minor != 1 || v.patch != (int)DDK_BUILD || v.name_len != 3) return fail("driver version is not 26.1.6967606", 0);
  // CAPTURE: build options 0x80020010 and flags 0x20 (meaning not looked up).
  struct in_connect ic = {0x80020010u, DDK_BUILD, DDK_VERSION, 0x20}; struct out_connect oc = {0};
  if (br("CONNECT", 1, 0, &ic, sizeof ic, &oc, sizeof oc, 8)) return -1;
  if (!dry && oc.bvnc != BVNC) return fail("unexpected BVNC", 0);
  struct in_align ia = {(uint64_t)(uintptr_t)align_checks, 36}; struct out_err oe = {0};
  return br("ALIGNMENTCHECK", 1, 10, &ia, sizeof ia, &oe, sizeof oe, 0);
}

// Heap bases by index, heap config 0 (6.25 output in the captures; checked at run time).
static const uint64_t heap_base[16] = {0x8000, 0x8000000000, 0xb800000000, 0xda00000000, 0xe000000000, 0xe900000000, 0xeb00000000, 0xec00000000,
  0xec40000000, 0xed00000000, 0xee00000000, 0xef00000000, 0xf000000000, 0xf200000000, 0xfa00000000, 0xfa40000000};
static uint64_t ctx, priv, heaps[16];

// Buffers the CPU cannot read, so they are not in tri_va.bin. The vendor allocates them without ZERO_ON_ALLOC and submits no
// job before this render, so their start contents cannot matter (inferred). Ours are zeroed (bit 31) to be repeatable, except 0x8000122000.
// Flags are the vendor's otherwise; DENY_MOVE (bit 38) and the PM device flag (bit 26) are needed by the PM buffers.
struct buf { uint64_t va, size, flags; const char *name; uint64_t pmr, res; void *cpu; };
#define Z 0x80000000ull
static struct buf hidden[] = {
  {0x8000023000, 0x1000, Z | 0x303, "", 0, 0, 0}, {0x8000024000, 0x19000, Z | 0x303, "", 0, 0, 0}, {0x800003d000, 0x19000, Z | 0x303, "", 0, 0, 0},
  {0x8000056000, 0x1000, Z | 0x3, "", 0, 0, 0}, {0x8000057000, 0x19000, Z | 0x303, "", 0, 0, 0}, {0x8000070000, 0x19000, Z | 0x303, "", 0, 0, 0},
  {0x8000089000, 0x19000, Z | 0x303, "", 0, 0, 0}, {0x80000a2000, 0x19000, Z | 0x303, "", 0, 0, 0}, {0x80000bb000, 0x1000, Z | 0x3, "", 0, 0, 0},
  {0xeb00000000, 0x1000, Z | 0x303, "", 0, 0, 0},
  {0x80000bc000, 0x19000, Z | 0x303, "", 0, 0, 0}, {0x80000d5000, 0x19000, Z | 0x303, "", 0, 0, 0}, {0x80000ee000, 0x19000, Z | 0x303, "", 0, 0, 0},
  {0x8000107000, 0x19000, Z | 0x303, "", 0, 0, 0},
  {0x8000122000, 0x1000, 0x500000000000103ull, "", 0, 0, 0},
  {VA_IMAGE, 0x2000, Z | 0x333, "rawtex colour", 0, 0, 0},
};
#define NHIDDEN ((int)(sizeof hidden / sizeof hidden[0]))
static struct buf spill = {VA_SPILL, 0x240000, 0x40303, "Spill buffer", 0, 0, 0};
static struct buf *image = &hidden[15];
_Static_assert(sizeof hidden / sizeof hidden[0] == 16, "image index");
// PM buffers: the global free list, then per HWRT set a local free list, MLists and a PM state buffer.
static struct buf pm_global = {0xfa40000000, 0x41000, 0x4004004103ull, "PMFreeListAndStateBuffer", 0, 0, 0};
static struct buf pm_fl[3] = {{0xfa40041000, 0x1000, 0x4004004103ull, "PMFreeListAndStateBuffer", 0, 0, 0}, {0xfa40042000, 0x1000, 0x4004004103ull, "PMFreeListAndStateBuffer", 0, 0, 0},
  {0xfa40043000, 0x1000, 0x4004004103ull, "PMFreeListAndStateBuffer", 0, 0, 0}};
static struct buf pm_ml[3] = {{0xfa00000000, 0x2000, 0x4000103, "MLIST", 0, 0, 0}, {0xfa00004000, 0x2000, 0x4000103, "MLIST", 0, 0, 0}, {0xfa00007000, 0x2000, 0x4000103, "MLIST", 0, 0, 0}};
static struct buf pm_st[3] = {{0xfa00003000, 0x1000, 0x4004103, "PMRenderStateBuffer", 0, 0, 0}, {0xfa00006000, 0x1000, 0x4004103, "PMRenderStateBuffer", 0, 0, 0},
  {0xfa00009000, 0x1000, 0x4004103, "PMRenderStateBuffer", 0, 0, 0}};
static const uint64_t tail_ptr[3] = {0x8000020400, 0x8000020b00, 0x8000020e00}; // CAPTURE: 130.11 tail pointer arrays (1 entry each)
static struct buf prep[40]; static int nprep;
// SPM buffer of the partial-render program (ptrcheck.py spm(): PDS 0xda0001d980 word 0 -> DOUTU -> USC words 0-3 =
// scattered size and address, ATTACH-NOTES 16). Allocated here when no prepared buffer holds it; the overlap check
// then refuses inputs whose SPM falls on another buffer (k02rep, pmrep: inside the colour target).
static struct buf spmbuf = {0, 0, Z | 0x303, "rawtex SPM", 0, 0, 0};
static int bgra; // 3D +0xf8 = 0x00182900: BGRA8 linear 32x32 target; pixels compared after an R/B swap
static uint64_t guest_va; static int guest_fd = -1; // --guest

static uint64_t heap_of(uint64_t va) { int b = 0; for (int i = 0; i < 16; i++) if (heap_base[i] <= va && heap_base[i] >= heap_base[b]) b = i; return heaps[b]; }
static int alloc_buf(struct buf *b) {
  uint32_t maptable[1] = {0}, nvirt = b == &spill ? 0x240 : 1;
  const char *ann = b->name[0] ? b->name : "PMR sub-allocated";
  if (guest_va && b->va == guest_va) { // --guest: memfd mapping wrapped with 22.0, then 6.16 as below
    if (dry) b->cpu = calloc(1, b->size); else {
      guest_fd = (int)syscall(279 /* memfd_create, arm64 */, "rawtex-guest", 1u /* MFD_CLOEXEC */);
      if (guest_fd < 0 || ftruncate(guest_fd, (off_t)b->size)) return fail("memfd", (uint32_t)errno);
      b->cpu = mmap(0, b->size, PROT_READ | PROT_WRITE, MAP_SHARED, guest_fd, 0);
      if (b->cpu == MAP_FAILED) { b->cpu = 0; return fail("mmap memfd", (uint32_t)errno); }
    }
    if (!b->cpu) return fail("guest buffer", 0);
    b->flags = 0x1833;
    struct in_wrap iw = {(uint64_t)(uintptr_t)b->cpu, b->flags, b->size}; struct out_handle ow = {0};
    if (br("PHYSMEMWRAPEXTMEM", 22, 0, &iw, sizeof iw, &ow, sizeof ow, 8)) return -1;
    b->pmr = ow.h;
    struct in_map im = {b->va, b->flags & 0x7fffbfffull, b->size, heap_of(b->va), b->pmr}; struct out_handle oh = {0};
    if (br("DEVMEMINTRESERVERANGEANDMAPPMR", 6, 16, &im, sizeof im, &oh, sizeof oh, 8)) return -1;
    b->res = oh.h;
    printf("LOG guest 0x%llx size 0x%llx memfd %d cpu %p wrapped pmr 0x%llx\n", (unsigned long long)b->va, (unsigned long long)b->size, guest_fd, b->cpu, (unsigned long long)b->pmr);
    return 0;
  }
  struct in_alloc ia = {b->flags, b->size, (uint64_t)(uintptr_t)maptable, (uint64_t)(uintptr_t)ann, (uint32_t)strlen(ann) + 1, 12, 1, nvirt, 0, (uint32_t)getpid()};
  struct out_alloc oa = {0};
  if (br("PHYSMEMNEWRAMBACKEDPMR", 6, 8, &ia, sizeof ia, &oa, sizeof oa, 16)) return -1;
  b->pmr = oa.pmr;
  // Mapping flags in every captured call: alloc flags without bits 14, 31 and 32 up.
  struct in_map im = {b->va, b->flags & 0x7fffbfffull, b->size, heap_of(b->va), b->pmr}; struct out_handle oh = {0};
  if (br("DEVMEMINTRESERVERANGEANDMAPPMR", 6, 16, &im, sizeof im, &oh, sizeof oh, 8)) return -1;
  b->res = oh.h;
  if (b == &spill) { // the vendor adds pages 1..0x17f right away
    static uint32_t pages[0x17f]; for (uint32_t i = 0; i < 0x17f; i++) pages[i] = i + 1;
    struct in_sparse is = {b->res, (uint64_t)(uintptr_t)pages, 0x17f}; struct out_err oe = {0};
    if (br("SPARSEADDBACKING", 6, 18, &is, sizeof is, &oe, sizeof oe, 0)) return -1;
  }
  if ((b->flags & 0x30) == 0x30) { // CPU mapping: offset = PMR handle << 12 (measured in every vendor mmap)
    void *p = dry ? calloc(1, b->size) : mmap(0, b->size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, (off_t)(b->pmr << 12));
    if (!p || p == MAP_FAILED) return fail("mmap", (uint32_t)errno);
    b->cpu = p;
  }
  return 0;
}

// Texture-state pages: page index in the reservation, contents from tri_va.bin. Vendor order: 6.31, then per page 6.8, mmap, 6.33.
static struct ts { uint32_t index; uint64_t pmr; void *cpu; uint32_t data[1024]; int have; } tsp[2] = {{0x3ffff, 0, 0, {0}, 0}, {0, 0, 0, {0}, 0}};
static uint64_t ts_res;
struct in_reserve { uint64_t base, size, heap; } P;              // 6.31 (24 bytes in, 12 out: handle, error)
struct in_mappages { uint64_t flags, pmr, res; uint32_t count, pmr_page, index; } P; // 6.33 (36 in, 4 out)
_Static_assert(sizeof(struct in_reserve) == 24 && sizeof(struct in_mappages) == 36, "6.31 6.33");
// 13.1 CACHEOPEXEC {CPU address, offset, size, PMR, op} (op 1 clean, 2 invalidate; layout and ops measured on this
// phone by memprobe wrap-fill, MEMSHARE-NOTES). The texture-state PMRs (flags 0x1833) are CPU_CACHE_INCOHERENT (bits
// 11-13 = 3): CPU writes to them stay in the CPU cache until cleaned; the GPU is not IO-coherent here (MEMSHARE-NOTES).
struct in_cacheop { uint64_t addr, offset, size, pmr; uint32_t op; } P;
_Static_assert(sizeof(struct in_cacheop) == 36, "13.1");
static int cacheop(const char *what, void *cpu, uint64_t pmr, uint64_t size, uint32_t op) {
  struct in_cacheop ic = {(uint64_t)(uintptr_t)cpu, 0, size, pmr, op}; struct out_err oe = {0};
  int r = br("CACHEOPEXEC", 13, 1, &ic, sizeof ic, &oe, sizeof oe, 0);
  printf("CACHE %s op %u size 0x%llx -> %s\n", what, op, (unsigned long long)size, r ? "ERROR" : "ok"); return r;
}
static int do_texstate(void) {
  struct in_reserve ir = {TS_BASE, TS_SIZE, heaps[12]}; struct out_handle oh = {0};
  if (br("DEVMEMINTRESERVERANGE", 6, 31, &ir, sizeof ir, &oh, sizeof oh, 8)) return -1;
  ts_res = oh.h;
  for (int i = 0; i < 2; i++) {
    static const char ann[] = "image_state[?:?]"; uint32_t maptable[1] = {0};
    struct in_alloc ia = {0x1833, 0x1000, (uint64_t)(uintptr_t)maptable, (uint64_t)(uintptr_t)ann, sizeof ann, 12, 1, 1, 0, (uint32_t)getpid()};
    struct out_alloc oa = {0};
    if (br("PHYSMEMNEWRAMBACKEDPMR", 6, 8, &ia, sizeof ia, &oa, sizeof oa, 16)) return -1;
    tsp[i].pmr = oa.pmr;
    void *p = dry ? calloc(1, 0x1000) : mmap(0, 0x1000, PROT_READ | PROT_WRITE, MAP_SHARED, fd, (off_t)(oa.pmr << 12));
    if (!p || p == MAP_FAILED) return fail("mmap texture-state page", (uint32_t)errno);
    tsp[i].cpu = p; volatile uint32_t *d = p;
    for (int j = 0; j < 1024; j++) d[j] = tsp[i].data[j];
    __sync_synchronize();
    for (int j = 0; j < 1024; j++) if (d[j] != tsp[i].data[j]) return fail("texture-state page readback, word", (uint32_t)j);
    if (cacheop(i ? "texture-state page 0 (images)" : "texture-state page 0x3ffff (samplers)", p, oa.pmr, 0x1000, 1)) return -1;
    printf("LOG texture-state page 0x%x pmr 0x%llx cpu %p\n", tsp[i].index, (unsigned long long)oa.pmr, p);
    struct in_mappages im = {0x301, oa.pmr, ts_res, 1, 0, tsp[i].index}; struct out_err oe = {0};
    if (br("DEVMEMINTMAPPAGES", 6, 33, &im, sizeof im, &oe, sizeof oe, 0)) return -1;
  }
  return 0;
}
static int is_ts(uint64_t va) { return va >= TS_BASE && va < TS_BASE + TS_SIZE; }

// Every mapped range (hidden, spill, prepared, PM, the whole reservation) must be disjoint.
static uint32_t *prep_word(uint64_t va) {
  for (int i = 0; i < nprep; i++) if (prep[i].va <= va && va + 4 <= prep[i].va + prep[i].size) return (uint32_t *)prep[i].cpu + (va - prep[i].va) / 4;
  return 0;
}
static uint64_t unscatter(uint32_t hi, uint32_t lo) {
  static const int H[][2] = {{16, 14}, {17, 13}, {18, 10}, {19, 3}, {20, 5}, {21, 8}, {22, 7}, {23, 6}, {24, 4}, {25, 11}}, L[][2] = {{12, 6}, {13, 5}, {14, 4}, {15, 3}};
  uint64_t a = 0; for (int i = 0; i < 10; i++) if (hi >> 16 >> H[i][1] & 1) a |= 1ull << H[i][0];
  for (int i = 0; i < 4; i++) if ((lo & 0xff) >> L[i][1] & 1) a |= 1ull << L[i][0];
  return a;
}
static int find_spm(void) {
  uint32_t *u = prep_word(0xda0001d980ull);
  if (!u || *u >> 16 != 0x9) { printf("LOG no partial-render program\n"); return 0; }
  uint64_t b = 0xe000000000ull + ((uint64_t)(*u & 0xfffffff) << 2); uint32_t w[4];
  for (int i = 0; i < 4; i++) { uint32_t *p = prep_word(b + 4 * i); if (!p) return fail("partial-render USC program not in tri_va.bin", i); w[i] = *p; }
  uint64_t va = 0x8000000000ull | unscatter(w[2], w[3]), n = unscatter(w[0], w[1]);
  if (!n || va & 0xfff || n & 0xfff) return fail("SPM address/size not whole pages", (uint32_t)n);
  for (int i = 0; i < nprep; i++) if (prep[i].va <= va && va + n <= prep[i].va + prep[i].size) { printf("LOG SPM 0x%llx size 0x%llx inside prepared buffer\n", (unsigned long long)va, (unsigned long long)n); return 0; }
  spmbuf.va = va; spmbuf.size = n; printf("LOG SPM 0x%llx size 0x%llx: own buffer\n", (unsigned long long)va, (unsigned long long)n); return 0;
}
static int overlaps(void) {
  struct { uint64_t a, n; } r[80]; int k = 0;
  for (int i = 0; i < NHIDDEN; i++) { r[k].a = hidden[i].va; r[k++].n = hidden[i].size; }
  r[k].a = spill.va; r[k++].n = spill.size; r[k].a = pm_global.va; r[k++].n = pm_global.size;
  for (int i = 0; i < 3; i++) { r[k].a = pm_fl[i].va; r[k++].n = 0x1000; r[k].a = pm_ml[i].va; r[k++].n = 0x2000; r[k].a = pm_st[i].va; r[k++].n = 0x1000; }
  r[k].a = TS_BASE; r[k++].n = TS_SIZE;
  if (spmbuf.va) { r[k].a = spmbuf.va; r[k++].n = spmbuf.size; }
  for (int i = 0; i < nprep; i++) { r[k].a = prep[i].va; r[k++].n = prep[i].size; }
  for (int i = 0; i < k; i++) for (int j = i + 1; j < k; j++) if (r[i].a < r[j].a + r[j].n && r[j].a < r[i].a + r[i].n) {
    fprintf(stderr, "STOP: VA ranges overlap: 0x%llx+0x%llx and 0x%llx+0x%llx\n", (unsigned long long)r[i].a, (unsigned long long)r[i].n,
      (unsigned long long)r[j].a, (unsigned long long)r[j].n); return -1; }
  printf("ok %d VA ranges disjoint\n", k); return 0;
}

static struct { uint32_t frag[0x78 / 4], geom[0xf8 / 4], ta[176 / 4], d3[584 / 4], tdm[56 / 4]; } cmd;
static int load_cmd(void) {
  FILE *f = fopen("tri.cmd", "rb"); if (!f) return fail("tri.cmd", (uint32_t)errno);
  size_t n = fread(&cmd, 1, sizeof cmd, f); int more = fgetc(f) != EOF; fclose(f);
  if (n != sizeof cmd || more) return fail("tri.cmd size", (uint32_t)n);
  if (cmd.ta[4] != 0x00122100 || (cmd.ta[6] != 0x00020d80 && cmd.ta[6] != 0x00020e00) || cmd.ta[33] != 0x001f001f || cmd.d3[26] != 0x001f001f) return fail("tri.cmd is not the 32x32 baseline", cmd.ta[33]);
  if (cmd.d3[0xf8 / 4] != 0x001a2100 && cmd.d3[0xf8 / 4] != 0x00182900) return fail("tri.cmd is not a linear target form (3D +0xf8)", cmd.d3[0xf8 / 4]);
  bgra = cmd.d3[0xf8 / 4] == 0x00182900; if (bgra) printf("LOG BGRA8 linear target\n");
  for (int i = 0; i < 14; i++) if (cmd.tdm[i]) return fail("tri.cmd has a copy command; rawtex makes no copy", (uint32_t)i);
  return 0;
}

// Reads tri_va.bin first (no driver calls), so the overlap check runs before anything is allocated.
static int read_inputs(void) {
  FILE *f = fopen("tri_va.bin", "rb"); if (!f) return fail("tri_va.bin", (uint32_t)errno);
  static uint32_t pg[1024]; uint64_t h[3]; static uint32_t *data[40];
  while (fread(h, 8, 3, f) == 3) {
    if (h[1] & 0xfff || h[1] > 0x100000 || (h[2] & 0x30) != 0x30) { fclose(f); return fail("tri_va.bin record", (uint32_t)nprep); }
    if (h[2] >> 63 && is_ts(h[0])) { // texture-state page
      int i = h[0] == TS_BASE + 0x3ffffull * 4096 ? 0 : h[0] == TS_BASE ? 1 : -1;
      if (i < 0 || h[1] != 0x1000 || (h[2] & 0xffff) != 0x1833 || tsp[i].have) { fclose(f); return fail("texture-state record", (uint32_t)nprep); }
      if (fread(tsp[i].data, 4096, 1, f) != 1) { fclose(f); return fail("short tri_va.bin", 0); }
      tsp[i].have = 1; continue;
    }
    if (nprep == 40) { fclose(f); return fail("tri_va.bin: more than 40 buffers", 40); }
    uint64_t fl = h[2] >> 63 ? 0x333 : h[2]; // 6.33-mapped VkDeviceMemory page: ours is a plain CPU-visible 6.16 buffer
    prep[nprep] = (struct buf){h[0], h[1], fl, "", 0, 0, 0};
    data[nprep] = malloc(h[1]); if (!data[nprep]) { fclose(f); return fail("malloc", 0); }
    for (uint64_t k = 0; k < h[1] / 4; k += 1024) {
      if (fread(pg, 4096, 1, f) != 1) { fclose(f); return fail("short tri_va.bin", (uint32_t)nprep); }
      memcpy(data[nprep] + k, pg, 4096);
    }
    prep[nprep].cpu = data[nprep]; nprep++;
  }
  fclose(f);
  if (nprep < 20 || !tsp[0].have || !tsp[1].have) return fail("tri_va.bin needs 20..40 buffers and both texture-state pages, buffers", (uint32_t)nprep);
  if (find_spm()) return -1;
  for (int i = 0; i < nprep; i++) if (prep[i].va == VA_IMAGE + 0x1000) { image->size = 0x1000; words_img = 0x400; printf("LOG target 0x1000 bytes (prepared buffer at 0x%llx)\n", (unsigned long long)prep[i].va); }
  return overlaps();
}

static int do_alloc(void) {
  struct in_ctx ic = {0}; struct out_ctx oc = {0};
  if (br("DEVMEMINTCTXCREATE", 6, 9, &ic, sizeof ic, &oc, sizeof oc, 16)) return -1;
  ctx = oc.ctx; priv = oc.priv;
  for (uint32_t i = 0; i < 16; i++) {
    char hname[160] = {0}; struct in_hdetail ih = {(uint64_t)(uintptr_t)hname, 0, i, sizeof hname}; struct out_hdetail oh = {0};
    if (br("HEAPCFGHEAPDETAILS", 6, 25, &ih, sizeof ih, &oh, sizeof oh, 32)) return -1;
    if (!dry && oh.base != heap_base[i]) return fail("heap layout differs from the capture, heap", i);
    struct in_heap ihc = {ctx, 0, i}; struct out_handle ohc = {0};
    if (br("DEVMEMINTHEAPCREATE", 6, 11, &ihc, sizeof ihc, &ohc, sizeof ohc, 8)) return -1;
    heaps[i] = ohc.h;
  }
  if (do_texstate()) return -1;
  for (int i = 0; i < NHIDDEN; i++) if (alloc_buf(&hidden[i])) return -1;
  if (alloc_buf(&spill)) return -1;
  if (spmbuf.va && alloc_buf(&spmbuf)) return -1;
  for (int i = 0; i < nprep; i++) {
    uint32_t *src = prep[i].cpu; prep[i].cpu = 0;
    if (alloc_buf(&prep[i])) return -1;
    volatile uint32_t *d = prep[i].cpu;
    for (uint64_t k = 0; k < prep[i].size / 4; k++) d[k] = src[k];
    __sync_synchronize();
    for (uint64_t k = 0; k < prep[i].size / 4; k++) if (d[k] != src[k]) return fail("readback of prepared buffer", (uint32_t)i);
    free(src);
    if (guest_va == prep[i].va && cacheop("guest texture after fill", prep[i].cpu, prep[i].pmr, prep[i].size, 1)) return -1;
  }
  if (guest_va) { int g = 0; for (int i = 0; i < nprep; i++) g += prep[i].va == guest_va; if (g != 1) return fail("--guest VA is not a prepared buffer", 0); }
  struct in_fbsc fb = {1, ctx}; struct out_err oe = {0};
  if (br("DEVMEMINVALIDATEFBSCTABLE", 6, 21, &fb, sizeof fb, &oe, sizeof oe, 0)) return -1;
  for (int i = 0; i < nprep; i++) printf("LOG prep 0x%llx size 0x%llx flags 0x%llx cpu-cache %llu pmr 0x%llx\n", (unsigned long long)prep[i].va,
    (unsigned long long)prep[i].size, (unsigned long long)prep[i].flags, (unsigned long long)(prep[i].flags >> 11 & 7), (unsigned long long)prep[i].pmr);
  printf("LOG target 0x%llx flags 0x%llx cpu-cache %llu pmr 0x%llx; texture-state flags 0x1833 cpu-cache 3\n", (unsigned long long)image->va,
    (unsigned long long)image->flags, (unsigned long long)(image->flags >> 11 & 7), (unsigned long long)image->pmr);
  printf("ok texture-state reservation + %d hidden + 1 sparse + %d prepared buffers\n", NHIDDEN, nprep); return 0;
}

static uint64_t rctx, fl_global, fl_local[3], rt[3][2], sync_block; static uint32_t sync_fw;
static int free_list(const struct buf *b, uint64_t global, uint32_t grow, uint32_t thr, uint32_t init, uint32_t max, uint64_t *out) {
  struct in_freelist in = {b->res, priv, global, grow, thr, init, max, 0}; struct out_handle o = {0};
  if (br("RGXCREATEFREELIST", 130, 12, &in, sizeof in, &o, sizeof o, 8)) return -1;
  *out = o.h; return 0;
}
static int do_context(void) {
  uint8_t fw0[16] = {0};
  struct in_rctx ir = {0, priv, (uint64_t)(uintptr_t)cmd.frag, (uint64_t)(uintptr_t)fw0, (uint64_t)(uintptr_t)cmd.geom, 1, 0, sizeof cmd.frag, 0, sizeof cmd.geom, 0xffffffffu, 0xffffffffu, 0};
  struct out_handle o = {0};
  if (br("RGXCREATERENDERCONTEXT", 130, 13, &ir, sizeof ir, &o, sizeof o, 8)) return -1;
  rctx = o.h;
  if (alloc_buf(&pm_global) || free_list(&pm_global, 0, 0x100, 0xd, 0x200, 0x10000, &fl_global)) return -1;
  for (int i = 0; i < 3; i++) { // the vendor's render uses the third set; 0xfa00002000 (prepared) lists all three
    if (alloc_buf(&pm_fl[i]) || free_list(&pm_fl[i], fl_global, 0, 0, 0x4a, 0x60, &fl_local[i]) || alloc_buf(&pm_ml[i]) || alloc_buf(&pm_st[i])) return -1;
    if (!i) {
      uint32_t dummy = 0; struct out_sync os = {0};
      if (br("ALLOCSYNCPRIMITIVEBLOCK", 2, 0, &dummy, 0, &os, sizeof os, 16)) return -1;
      sync_block = os.block; sync_fw = os.fwaddr;
    }
    for (uint32_t k = 0; k < 2; k++) {
      struct in_syncset ss = {sync_block, (uint32_t)i * 2 + k, 0}; struct out_err oe = {0};
      if (br("SYNCPRIMSET", 2, 2, &ss, sizeof ss, &oe, sizeof oe, 0)) return -1;
    }
    uint64_t tp[1] = {tail_ptr[i]}, fls[2] = {fl_local[i], fl_global};
    struct in_hwrt ih = {0, pm_ml[i].res, pm_st[i].res, (uint64_t)(uintptr_t)tp, (uint64_t)(uintptr_t)rt[i], (uint64_t)(uintptr_t)fls, 1}; struct out_handle oh = {0};
    if (br("RGXCREATEHWRTDATASET", 130, 11, &ih, sizeof ih, &oh, sizeof oh, 8)) return -1;
    if (dry) { rt[i][0] = ++dry_handle; rt[i][1] = ++dry_handle; }
    if (!rt[i][0] || !rt[i][1]) return fail("no HWRT handles, set", (uint32_t)i);
  }
  return 0;
}
// Read-only diagnostics after the wait; they print but never stop the program.
struct sync_fence_info_s { char obj[32], drv[32]; int32_t status; uint32_t flags; uint64_t ts; };
struct sync_file_info_s { char name[32]; int32_t status; uint32_t flags, num, pad; uint64_t fences; };
_Static_assert(sizeof(struct sync_file_info_s) == 56 && sizeof(struct sync_fence_info_s) == 80, "sync_file uapi");
static void diag(int fence) {
  if (dry) return;
  struct sync_fence_info_s fi[4]; memset(fi, 0, sizeof fi);
  struct sync_file_info_s si = {0}; si.num = 4; si.fences = (uint64_t)(uintptr_t)fi;
  if (ioctl(fence, 0xc0383e04u /* SYNC_IOC_FILE_INFO */, &si)) printf("diag FILE_INFO errno %d\n", errno);
  else { printf("diag fence '%s' status %d (1 = signalled ok, <0 = error) n=%u\n", si.name, si.status, si.num);
    for (uint32_t i = 0; i < si.num && i < 4; i++) printf("diag  %s/%s status %d\n", fi[i].drv, fi[i].obj, fi[i].status); }
  struct in_handle ih = {ctx}; struct { uint64_t addr; uint32_t err; } P fa = {0, 0};
  struct pvr_cmd c = {6, 29, (uint64_t)(uintptr_t)&ih, (uint64_t)(uintptr_t)&fa, sizeof ih, sizeof fa};
  int r = ioctl(fd, PVR_IOCTL, &c); printf("diag DEVMEMGETFAULTADDRESS ret %d err %u addr 0x%llx\n", r, fa.err, (unsigned long long)fa.addr);
  struct { uint32_t err, status; } P ds = {0, 0}; uint32_t dummy = 0;
  struct pvr_cmd c2 = {1, 11, (uint64_t)(uintptr_t)&dummy, (uint64_t)(uintptr_t)&ds, 0, sizeof ds};
  r = ioctl(fd, PVR_IOCTL, &c2); printf("diag GETDEVICESTATUS ret %d err %u status %u\n", r, ds.err, ds.status);
}

static int timeline(const char *name) {
  if (dry) return 10;
  int tl = open("/dev/pvr_sync", O_RDWR | O_CLOEXEC); char n[32] = {0}; snprintf(n, sizeof n, "%s", name);
  if (tl >= 0 && ioctl(tl, SYNC_RENAME_IOCTL, n)) { close(tl); tl = -1; }
  if (tl < 0) fail("pvr_sync timeline", (uint32_t)errno);
  return tl;
}
static int wait_fence(const char *what, int fence) { // 0 ok, -2 not signalled: then nothing may be freed
  if (dry) return 0;
  struct pollfd pf = {fence, POLLIN, 0}; double t0 = now(); int r = poll(&pf, 1, 2000);
  printf("diag %s fence: poll %d after %.0f us\n", what, r, now() - t0);
  if (r == 1) return 0;
  diag(fence);
  fprintf(stderr, "STOP: %s fence not signalled after 2 s. Not freeing; exiting.\n", what); return -2;
}

// --set: words of any CPU-mapped buffer. Read all records, check every old word, only then write; read back.
#define MAXREC 64
#define MAXW 16
static struct { uint64_t va; uint32_t n, old[MAXW], new_[MAXW]; volatile uint32_t *p; } rec[MAXREC];
static volatile uint32_t *cpu_of(uint64_t va, uint32_t n) {
  for (int i = 0; i < nprep; i++) if (prep[i].va <= va && va + 4ull * n <= prep[i].va + prep[i].size && prep[i].cpu) return (volatile uint32_t *)prep[i].cpu + (va - prep[i].va) / 4;
  for (int i = 0; i < 2; i++) { uint64_t b = TS_BASE + (uint64_t)tsp[i].index * 4096; if (b <= va && va + 4ull * n <= b + 0x1000 && tsp[i].cpu) return (volatile uint32_t *)tsp[i].cpu + (va - b) / 4; }
  return 0;
}
static int apply_set(void) {
  FILE *f = fopen(set_file, "r"); if (!f) return fail("set file", (uint32_t)errno);
  char line[1024]; int nrec = 0, ln = 0;
  while (fgets(line, sizeof line, f)) {
    ln++; char *c = strchr(line, '#'); if (c) *c = 0;
    char *q = line, *e; unsigned long long v[2 + 2 * MAXW]; int k = 0;
    for (;;) { while (*q == ' ' || *q == '\t' || *q == '\n' || *q == '\r') q++; if (!*q) break;
      if (k == 2 + 2 * MAXW) { fclose(f); return fail("set line too long, line", (uint32_t)ln); }
      v[k++] = strtoull(q, &e, 16); if (e == q || (*e && *e != ' ' && *e != '\t' && *e != '\n' && *e != '\r')) { fclose(f); return fail("set syntax, line", (uint32_t)ln); } q = e; }
    if (!k) continue;
    if (nrec == MAXREC || k < 4 || v[1] < 1 || v[1] > MAXW || (unsigned long long)k != 2 + 2 * v[1]) { fclose(f); return fail("set record, line", (uint32_t)ln); }
    uint64_t va = v[0]; uint32_t n = (uint32_t)v[1];
    if (va & 3) { fclose(f); return fail("set address unaligned, line", (uint32_t)ln); }
    volatile uint32_t *p = cpu_of(va, n);
    if (!p) { fclose(f); return fail("set address not inside one CPU-mapped buffer, line", (uint32_t)ln); }
    for (int j = 0; j < nrec; j++) if (va < rec[j].va + 4ull * rec[j].n && rec[j].va < va + 4ull * n) { fclose(f); return fail("set records overlap, line", (uint32_t)ln); }
    rec[nrec].va = va; rec[nrec].n = n; rec[nrec].p = p;
    for (uint32_t i = 0; i < n; i++) { if (v[2 + i] >> 32 || v[2 + n + i] >> 32) { fclose(f); return fail("set word over 32 bits, line", (uint32_t)ln); }
      rec[nrec].old[i] = (uint32_t)v[2 + i]; rec[nrec].new_[i] = (uint32_t)v[2 + n + i]; }
    nrec++;
  }
  fclose(f);
  if (!nrec) return fail("set file has no records", 0);
  for (int j = 0; j < nrec; j++) for (uint32_t i = 0; i < rec[j].n; i++) if (rec[j].p[i] != rec[j].old[i]) {
    fprintf(stderr, "STOP: set old word at 0x%llx is 0x%08x, file says 0x%08x. Nothing written.\n", (unsigned long long)(rec[j].va + 4 * i), rec[j].p[i], rec[j].old[i]); return -1; }
  for (int j = 0; j < nrec; j++) for (uint32_t i = 0; i < rec[j].n; i++) {
    rec[j].p[i] = rec[j].new_[i]; printf("SET 0x%llx 0x%08x -> 0x%08x\n", (unsigned long long)(rec[j].va + 4 * i), rec[j].old[i], rec[j].new_[i]); }
  __sync_synchronize();
  for (int j = 0; j < nrec; j++) for (uint32_t i = 0; i < rec[j].n; i++) if (rec[j].p[i] != rec[j].new_[i]) return fail("set readback, record", (uint32_t)j);
  for (int i = 0; i < nprep; i++) if (prep[i].va == guest_va && cacheop("guest texture after --set", prep[i].cpu, prep[i].pmr, prep[i].size, 1)) return -1;
  for (int i = 0; i < 2; i++) if (tsp[i].cpu && cacheop("texture-state page after --set", tsp[i].cpu, tsp[i].pmr, 0x1000, 1)) return -1;
  printf("ok set: %d records\n", nrec); return 0;
}

static int do_render(void) {
  int tla = timeline("rawtex-TA"), tl3 = timeline("rawtex-3D"); if (tla < 0 || tl3 < 0) return -1;
  cmd.ta[0xa0 / 4] = sync_fw + 0x10; // as rawtri: firmware address of this set's sync prim
  printf("LOG sync block 0x%llx fw 0x%x ta+0xa0 0x%08x rctx 0x%llx hwrt 0x%llx\n", (unsigned long long)sync_block, sync_fw, cmd.ta[0xa0 / 4],
    (unsigned long long)rctx, (unsigned long long)rt[2][0]);
  volatile uint32_t *im = image->cpu; for (uint32_t i = 0; i < words_img; i++) im[i] = i < 0x400 ? 0xa5a5a5a5u : 0; // pixels: sentinel (a store of zero shows), the rest zero
  __sync_synchronize(); cacheop("target sentinel clean", image->cpu, image->pmr, image->size, 1);
  uint32_t off[1] = {0x10}, v3d[1] = {2}, vta[1] = {1}, none[1] = {0}; uint64_t blk[1] = {sync_block}, noblk[1] = {0};
  char nta[32] = "TA", n3d[32] = "3D";
#define U(x) (uint64_t)(uintptr_t)(x)
  struct in_render in = {.hwrt = rt[2][0], .pr_block = sync_block, .rctx = rctx, .upd3d_off = U(off), .upd3d_val = U(v3d), .tafence_off = U(none), .tafence_val = U(none),
    .updta_off = U(off), .updta_val = U(vta), .sync_flags = U(none), .cmd3d = U(cmd.d3), .cmdta = U(cmd.ta), .name_ta = U(nta), .name_3d = U(n3d),
    .upd3d_blocks = U(blk), .tafence_blocks = U(noblk), .updta_blocks = U(blk), .sync_pmrs = U(noblk), .check_ta = -1, .check_3d = -1, .tl_ta = tla, .tl_3d = tl3,
    .size3d = sizeof cmd.d3, .n_upd3d = 1, .n_updta = 1, .job_ref = 1, .pr_off = 0x10, .pr_val = 1, .sizeta = sizeof cmd.ta, .kick3d = 1, .kickpr = 1, .kickta = 1};
  struct out_render o = {0, -1, -1};
  __sync_synchronize();
  double t0 = now();
  if (br("RGXKICKTA3D2", 130, 10, &in, sizeof in, &o, sizeof o, 0)) return -1;
  double t1 = now();
  int r = wait_fence("TA", o.fence_ta); if (!r) r = wait_fence("3D", o.fence_3d);
  double t2 = now();
  if (r) return r;
  // PHONE-RUNS "Changed rules": both fences within 5 ms after the kick call returned and 20 ms including the call.
  printf("TIMING kick call %.0f us, fences done %.0f us after it, %.0f us in total\n", t1 - t0, t2 - t1, t2 - t0);
  if (!dry && (t2 - t1 > 5000 || t2 - t0 > 20000)) { fprintf(stderr, "STOP: render slower than 5 ms after the kick or 20 ms in total\n"); slow = 1; }
  diag(o.fence_3d);
  return 0;
}
static int covered(int x, int y) { if (has_map) return 1; int half = y >= 9 && y <= 23 ? (y - 9) / 2 + 1 : 0; return x + half >= 16 && x < 16 + half; }
static int near(uint32_t a, uint32_t b) { for (int i = 0; i < 32; i += 8) { int d = (int)(a >> i & 0xff) - (int)(b >> i & 0xff); if (d > (int)tol || d < -(int)tol) return 0; } return 1; }
// The linear target: words 0..0x3ff are the 32x32 picture; 0x400..0x7ff must stay zero. FNV-1a hash over all 0x800 words (mkown rule).
static int check_target1(const char *tag) {
  volatile uint32_t *px = image->cpu; uint32_t h = 0x811c9dc5u, ok = 0, bad = 0, outside = 0, hit = 0;
  for (uint32_t i = 0; i < words_img; i++) { uint32_t w = dry ? 0 : px[i]; for (int b = 0; b < 4; b++) h = (h ^ (w >> (8 * b) & 0xff)) * 0x01000193u; if (i >= 0x400) outside += w != 0; }
  for (uint32_t y = 0; y < SIZE; y++) {
    char row[SIZE + 1]; row[SIZE] = 0;
    for (uint32_t x = 0; x < SIZE; x++) {
      uint32_t w = dry ? 0 : px[y * SIZE + x]; if (bgra) w = (w & 0xff00ff00u) | (w >> 16 & 0xff) | (w & 0xff) << 16;
      uint32_t ex = has_map ? emap[y * SIZE + x] : expect, want = covered((int)x, (int)y) ? ex : CLEAR_WORD;
      int good = covered((int)x, (int)y) ? near(w, ex) : w == CLEAR_WORD;
      row[x] = covered((int)x, (int)y) && good ? '#' : w == CLEAR_WORD ? '.' : w == 0 ? '-' : w == 0xa5a5a5a5u ? 's' : '?';
      hit += covered((int)x, (int)y) && good;
      if (good) ok++; else if (bad++ < 8) printf("BAD x=%u y=%u got 0x%08x want 0x%08x\n", x, y, w, want);
    }
    printf("ROW %s %3u %s\n", tag, y, row);
  }
  printf("TARGET %s HASH %08x\n", tag, h);
  if (!has_expect && !has_map) { printf("RESULT %s (no --expect) inside=%u\n", tag, hit); return 0; }
  printf("RESULT %s %s ok=%u bad=%u inside=%u written_outside=%u (expect 0x%08x tol %u)\n", tag, bad || outside ? "FAIL" : "PASS", ok, bad, hit, outside, expect, tol);
  return bad || outside ? 1 : 0;
}

// Clean-up (rawtri's order, then the reservation, then memory, then disconnect). Every call is printed with its result;
// an error does not end the clean-up (the remaining handles are still released; closing the node does the rest).
static int nclean_err;
static void cu(const char *n, uint32_t g, uint32_t f, uint64_t h) {
  if (!h) return;
  struct in_handle i = {h}; struct out_err o = {0}; int r = br(n, g, f, &i, sizeof i, &o, sizeof o, 0);
  printf("CLEAN %s %u.%u -> %s\n", n, g, f, r ? "ERROR" : "ok"); nclean_err += r != 0;
}
static void cu_buf(struct buf *b) {
  if (b->cpu) { if (dry) free(b->cpu); else munmap(b->cpu, b->size); b->cpu = 0; }
  cu("DEVMEMINTUNRESERVERANGE", 6, 17, b->res); b->res = 0; cu("PMRUNREFPMR", 6, 7, b->pmr); b->pmr = 0;
}
static void cleanup(void) {
  for (int i = 2; i >= 0; i--) { for (int k = 1; k >= 0; k--) cu("RGXDESTROYHWRTDATASET", 130, 0, rt[i][k]); cu("RGXDESTROYFREELIST", 130, 5, fl_local[i]); }
  cu("RGXDESTROYFREELIST", 130, 5, fl_global); cu("RGXDESTROYRENDERCONTEXT", 130, 6, rctx); cu("FREESYNCPRIMITIVEBLOCK", 2, 1, sync_block);
  for (int i = 2; i >= 0; i--) { cu_buf(&pm_st[i]); cu_buf(&pm_ml[i]); cu_buf(&pm_fl[i]); }
  cu_buf(&pm_global);
  // The texture-state reservation is not released by calls of ours: the 6.34/6.32 packet layouts are not captured (the
  // vendor never sends them) and we send no guessed packets. Only the CPU mappings go; the two PMRs, heap 12 (which holds
  // the reservation) and the memory context are left to the disconnect/close, as for the vendor.
  for (int i = 0; i < 2; i++) if (tsp[i].cpu) { if (dry) free(tsp[i].cpu); else munmap(tsp[i].cpu, 0x1000); tsp[i].cpu = 0; }
  for (int i = nprep - 1; i >= 0; i--) if (prep[i].pmr) cu_buf(&prep[i]);
  cu_buf(&spill);
  if (spmbuf.pmr) cu_buf(&spmbuf);
  if (guest_fd >= 0) { close(guest_fd); guest_fd = -1; }
  for (int i = NHIDDEN - 1; i >= 0; i--) cu_buf(&hidden[i]);
  for (int i = 15; i >= 0; i--) if (i != 12) cu("DEVMEMINTHEAPDESTROY", 6, 12, heaps[i]);
  if (fd >= 0 || dry) { uint32_t dummy = 0; struct out_err o = {0}; int r = br("DISCONNECT", 1, 1, &dummy, 0, &o, sizeof o, 0);
    printf("CLEAN DISCONNECT 1.1 -> %s\n", r ? "ERROR" : "ok"); nclean_err += r != 0; }
  printf("CLEANUP done, %d errors\n", nclean_err);
}

// The target is read twice: as it is, then after a 13.1 invalidate of its range; both results printed, the second counts.
static int check_target(void) {
  int a = check_target1("before-invalidate");
  cacheop("target invalidate", image->cpu, image->pmr, image->size, 2);
  int b = check_target1("after-invalidate");
  printf("TARGET READS %s\n", a == b ? "agree" : "DIFFER (stale CPU view before the invalidate)");
  return b;
}
int main(int argc, char **argv) {
  char *av[8]; int ac = 0;
  for (int i = 0; i < argc; i++) {
    if (i && i + 1 < argc && !strcmp(argv[i], "--set")) { set_file = argv[++i]; continue; }
    if (i && i + 1 < argc && !strcmp(argv[i], "--map")) { map_file = argv[++i]; continue; }
    if (i && i + 1 < argc && !strcmp(argv[i], "--expect")) { char *e; expect = (uint32_t)strtoul(argv[++i], &e, 16); if (*e) return 2; has_expect = 1; continue; }
    if (i && i + 1 < argc && !strcmp(argv[i], "--guest")) { char *e; guest_va = strtoull(argv[++i], &e, 16); if (*e || !guest_va || guest_va & 0xfff) return 2; continue; }
    if (i && i + 1 < argc && !strcmp(argv[i], "--tol")) { tol = (uint32_t)atoi(argv[++i]); if (tol > 8) return 2; continue; }
    if (ac == 7) return 2;
    av[ac++] = argv[i];
  }
  av[ac] = 0; argv = av; argc = ac;
  if (argc >= 3 && !strcmp(argv[1], "--dry")) { dry = 1; argv++; argc--; }
  int stage = argc != 2 ? 0 : !strcmp(argv[1], "--connect") ? 1 : !strcmp(argv[1], "--alloc") ? 2 : !strcmp(argv[1], "--kick") ? 4 : 0;
  if (map_file) { FILE *mf = fopen(map_file, "r"); int k = 0; unsigned v;
    if (!mf) return 2; while (k < 1024 && fscanf(mf, "%x", &v) == 1) emap[k++] = v; fclose(mf);
    if (k != 1024) { fprintf(stderr, "--map: %d words, 1024 needed\n", k); return 2; } has_map = 1; }
  if (!stage || ((set_file || has_expect || has_map || guest_va) && stage != 4)) {
    fprintf(stderr, "usage: rawtex [--dry] --connect | --alloc | --kick [--set FILE] [--expect ABGR_HEX] [--tol N]\n"); return 2; }
  setvbuf(stdout, 0, _IOLBF, 0);
  if (stage >= 4 && load_cmd()) return 1;
  if (stage >= 2 && read_inputs()) return 1; // overlap check before any driver call
  if (!dry) { fd = open("/dev/dri/renderD128", O_RDWR | O_CLOEXEC); if (fd < 0) { fprintf(stderr, "STOP: open renderD128 errno %d\n", errno); return 1; } }
  int r = do_connect(), wrong = 0;
  if (!r && stage >= 2) r = do_alloc();
  if (!r && stage >= 4 && set_file) r = apply_set(); // after the buffers are filled, before any GPU job
  if (!r && stage >= 4) r = do_context();
  if (!r && stage >= 4) r = do_render();
  if (!r && stage >= 4) wrong = check_target();
  // Clean-up on every path except a fence that never signalled (r == -2: the GPU may still use the memory).
  if (r == -2) printf("NO CLEANUP: fence not signalled\n"); else if (stage >= 2) cleanup();
  if (fd >= 0) close(fd);
  printf("%s\n", r ? "FAILED" : slow ? "DONE, TOO SLOW (stop rule)" : wrong ? "DONE, WRONG PICTURE" : "DONE"); return r || wrong || slow ? 1 : 0;
}
