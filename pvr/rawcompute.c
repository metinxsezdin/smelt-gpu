// rawcompute: one compute (CDM) dispatch of one workgroup, submitted through the pvrsrvkm bridge without the
// vendor Vulkan libraries. Kernel driver build 26.1.6967606 only (checked before anything else).
// WORKS since 2026-12-17, also with our own code (see HANDOVER.md). Run only with iOS shut down.
//
//   rawcompute --connect                       DRM version, connect, alignment check, disconnect
//   rawcompute --alloc  [MASK]                 plus memory context, heaps, buffers, va.bin, CPU write/readback, free
//   rawcompute --submit [MASK [CODE EXPECT]]   plus compute context, one KickCDM, wait (2 s), check 1024 words, free
//   rawcompute --submit-own OWN [MASK [EXPECT]] as --submit, but also loads OWN (tools/pds.py own: va.bin format, records
//                                              u64 va, size, flags, data; flags bit 32 marks the control stream) and
//                                              takes the control stream from it (FW command +0x18 = its address).
//                                              MASK default 0xffffff, 0 = no vendor buffer at all. EXPECT: 1024 hex
//                                              words, default the vendor sub_3_4 model. Records must be page-aligned
//                                              and must not overlap each other, rawcompute's own buffers or the va.bin
//                                              buffers MASK selects: checked before the device is opened.
//   rawcompute --check-own OWN [MASK]          only that check, no device (also builds and runs on the Mac)
//
// MASK chooses vendor-prepared buffers from ./va.bin by index (made by vadump.c with capcomp sub_3_4.spv; it holds
// vendor shader code: do not commit it). Default 0xffffff = all CPU-readable 0x333 buffers. 0xe3fb10 is enough (4, 8, 9, 11-17,
// 22, 23); 0xe35110, only those the trace below reaches, is not (it lacks 11: the block-2 USC code 0xe00023aa80,
// stored >> 2; see PDS-NOTES.md section 5, inferred). Index 21 (the stream) is always written by us instead.
// CODE: a 256-byte file from tools/asm.py (asmrun's NEW.bin), written at the shader address; the PDS end word is
// recomputed from its length. EXPECT: text file with the 1024 expected words (hex). Without CODE the vendor's
// sub_3_4 code from va.bin runs and the expected words are computed here (t = r3 - r4).
//
// Pointer chain (measured, a1 capture): KickCDM FW command +0x18 -> control stream 0x8000371000;
// stream +0x24 -> PDS data 0xda0001d780 (low 32 bits of the PDS heap offset), +0x28 -> PDS code 0xda0001d700;
// PDS data +0x10 = 0x000924a0 = (0xe000249280 - 0xe000000000) >> 2 = the shader; +0x00 = 0x000924c9 = address of its
// last code word >> 2 (the "0x3780 word"). Stream +0x04 -> PDS data 0xda0001f000 = {0x8000391000 (constants),
// 0x8000020c00 (descriptor: 0x800036f000, size 0x1000)}. Stream +0x2c = workgroups - 1 (1, 2, 5 measured).
// Struct layouts: TI ti-img-rogue-driver 26.1.6967606, generated/volcanic/rgxcmp_bridge/common_rgxcmp_bridge.h.
// Values marked CAPTURE are copied from a fulllog.c capture, not explained.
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

// Expected values, all measured in every capture.
#define DDK_BUILD 6967606u          // 0x6a5136
#define DDK_VERSION 0x1a0001u       // 26.1
#define BVNC 0x470002099004bcull    // CONNECT output
#define HEAP_GENERAL 1u             // heap config 0, index 1
#define HEAP_BASE 0x8000000000ull
#define HEAP_LEN 0x2000000000ull
#define HEAP_RESERVED 0x20000ull
// GPU addresses chosen by the vendor driver in every run; we reuse them so copied words stay valid.
#define VA_AUX 0x8000022000ull      // the fill's 4 KiB status buffer; in va.bin, not referenced by the compute job, skipped
#define VA_STREAM 0x8000371000ull   // 128 KiB, compute control stream, +0x18 of the FW command (vendor-filled; we write it)
#define VA_FW1 0x8000056000ull      // 4 KiB, +0x20 of the FW command; vendor flags 0x3 (GPU only), contents never seen
#define VA_FW2 0x8000023000ull      // 4 KiB, +0x30 of the FW command; vendor flags 0x303 (GPU only), contents never seen
#define VA_DST 0x800036f000ull      // storage buffer (descriptor at 0x8000020c00 holds this address and size 0x1000)
#define DST_SIZE 0x2000u            // vendor reserved 0x2000 here (6.31); the stream starts right after it
#define VA_SHADER 0xe000249280ull   // USC code of the dispatch: buffer 0xe000246000 + 0x3280
#define VA_PDSDATA 0xda0001d780ull  // PDS data of the dispatch: +0x00 end word, +0x10 start word (both code address >> 2)
#define VA_PDSDATA2 0xda0001d880ull // a second, identical copy (not referenced by the stream; patched the same way)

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
struct in_handle { uint64_t h; } P;
struct in_alloc { uint64_t flags, size, maptable, annot; uint32_t annot_len, log2page, nphys, nvirt, pdump, pid; } P;
struct out_alloc { uint64_t out_flags, pmr; uint32_t err; } P;
struct in_map { uint64_t addr, flags, len, heap, pmr; } P;
struct in_tctx { uint64_t robust, priv, fwcmd; int32_t prio; uint32_t flags, fwcmd_size, deadline_ms, ccb_u88; } P;
struct in_submit { uint64_t deadline_us, tctx, sync_flags, upd_off, upd_val, fwcmd, fence_name, sync_pmrs, upd_blocks;
  int32_t check_fence, export_fence, timeline; uint32_t ch1, ch2, upd_count, cmd_size, job_ref, pdump, sync_count; } P;
struct out_submit { uint32_t err; int32_t fence; } P;
_Static_assert(sizeof(struct in_connect) == 16 && sizeof(struct out_connect) == 17, "1.0");
_Static_assert(sizeof(struct in_align) == 12 && sizeof(struct out_ctx) == 24 && sizeof(struct in_hdetail) == 20, "1.10 6.9 6.25");
_Static_assert(sizeof(struct out_hdetail) == 52 && sizeof(struct in_heap) == 16 && sizeof(struct out_handle) == 12, "6.25 6.11");
_Static_assert(sizeof(struct in_alloc) == 56 && sizeof(struct out_alloc) == 20 && sizeof(struct in_map) == 40, "6.8 6.16");
_Static_assert(sizeof(struct in_tctx) == 44 && sizeof(struct in_submit) == 112 && sizeof(struct out_submit) == 8, "137");

struct drm_version_s { int32_t major, minor, patch; uint32_t pad; uint64_t name_len, name, date_len, date, desc_len, desc; };
_Static_assert(sizeof(struct drm_version_s) == 64, "drm_version");

static int fd = -1;
static int fail(const char *what, uint32_t err) { fprintf(stderr, "STOP at %s: %u\n", what, err); return -1; }

// One bridge call. err_off: byte offset of eError in the output, from the header.
static int br(const char *name, uint32_t g, uint32_t f, void *in, uint32_t insz, void *out, uint32_t outsz, uint32_t err_off) {
  struct pvr_cmd c = {g, f, (uint64_t)(uintptr_t)in, (uint64_t)(uintptr_t)out, insz, outsz};
  int r = ioctl(fd, PVR_IOCTL, &c);
  if (r) { fprintf(stderr, "STOP at %s (%u.%u): ioctl ret %d errno %d\n", name, g, f, r, errno); return -1; }
  uint32_t e; memcpy(&e, (uint8_t *)out + err_off, 4);
  if (e) { fprintf(stderr, "STOP at %s (%u.%u): PVRSRV error %u (names: include/pvrsrv_errors.h)\n", name, g, f, e); return -1; }
  printf("ok %s\n", name); return 0;
}
static int unref(const char *n, uint32_t g, uint32_t f, uint64_t h) { struct in_handle i = {h}; struct out_err o = {0}; return br(n, g, f, &i, sizeof i, &o, sizeof o, 0); }

// CAPTURE: client alignment table sent by the vendor (36 words). The kernel compares it with its
// own firmware struct layout, so a mismatch here means the FW interface differs from 26.1.6967606.
static const uint32_t align_checks[36] = {
  0x1b8, 0, 8, 0x1b0, 0x1b4, 0xf30, 8, 0xdb0, 0xde8, 0x448, 8, 0x234, 0x9a0, 0x910, 0x934, 0x958, 0x97c, 0xb0,
  0x10, 0x248, 0x10, 0x78, 8, 0x48, 0, 8, 0x10, 0x18, 0x20, 0x100, 0x50, 0x58, 0x70, 0x10, 0x38, 8};

static int do_connect(void) {
  char name[16] = {0}; struct drm_version_s v = {0}; v.name_len = sizeof name - 1; v.name = (uint64_t)(uintptr_t)name;
  if (ioctl(fd, DRM_VERSION_IOCTL, &v)) return fail("DRM_IOCTL_VERSION", errno);
  printf("drm %d.%d.%d %s\n", v.major, v.minor, v.patch, name);
  if (v.major != 0x1a || v.minor != 1 || v.patch != (int)DDK_BUILD || v.name_len != 3) return fail("driver version is not 26.1.6967606", 0);
  // CAPTURE: build options 0x80020010 and flags 0x20 (meaning not looked up).
  struct in_connect ic = {0x80020010u, DDK_BUILD, DDK_VERSION, 0x20}; struct out_connect oc = {0};
  if (br("CONNECT", 1, 0, &ic, sizeof ic, &oc, sizeof oc, 8)) return -1;
  if (oc.bvnc != BVNC) return fail("unexpected BVNC", 0);
  struct in_align ia = {(uint64_t)(uintptr_t)align_checks, 36}; struct out_err oe = {0};
  return br("ALIGNMENTCHECK", 1, 10, &ia, sizeof ia, &oe, sizeof oe, 0);
}
static int do_disconnect(void) { uint32_t dummy = 0; struct out_err o = {0}; return br("DISCONNECT", 1, 1, &dummy, 0, &o, sizeof o, 0); }

struct buf { uint64_t va, size, flags, pmr, res; void *cpu; };
static uint64_t ctx, priv, heap;
// ZERO_ON_ALLOC = bit 31; GPU r/w = bits 0-1, CPU r/w = bits 4-5.
static struct buf bufs[4] = {
  {VA_FW1, 0x1000, 0x80000033ull, 0, 0, 0},     // ours: zeroed and CPU-visible (vendor 0x3), so we can look at it afterwards
  {VA_FW2, 0x1000, 0x80000033ull, 0, 0, 0},     // ours: same (vendor 0x303)
  {VA_STREAM, 0x20000, 0x333, 0, 0, 0},         // CAPTURE flags 0x333
  {VA_DST, DST_SIZE, 0x80000033ull, 0, 0, 0},   // ours: vendor used 6.31+6.33; we use 6.8+6.16 as in rawfill
};

static int alloc_buf(struct buf *b, const char *ann) {
  uint32_t maptable[1] = {0};
  struct in_alloc ia = {b->flags, b->size, (uint64_t)(uintptr_t)maptable, (uint64_t)(uintptr_t)ann, (uint32_t)strlen(ann) + 1, 12, 1, 1, 0, (uint32_t)getpid()};
  struct out_alloc oa = {0};
  if (br("PHYSMEMNEWRAMBACKEDPMR", 6, 8, &ia, sizeof ia, &oa, sizeof oa, 16)) return -1;
  b->pmr = oa.pmr;
  struct in_map im = {b->va, b->flags & 0x7fffffffull, b->size, heap, b->pmr}; struct out_handle oh = {0};
  if (br("DEVMEMINTRESERVERANGEANDMAPPMR", 6, 16, &im, sizeof im, &oh, sizeof oh, 8)) return -1;
  b->res = oh.h;
  if (b->flags & 0x30) { // CPU mapping: offset = PMR handle << 12 (measured in every vendor mmap)
    void *p = mmap(0, b->size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, (off_t)(b->pmr << 12));
    if (p == MAP_FAILED) return fail("mmap", errno);
    b->cpu = p;
  }
  return 0;
}
static int free_buf(struct buf *b) {
  if (b->cpu) { munmap(b->cpu, b->size); b->cpu = 0; }
  if (b->res && unref("DEVMEMINTUNRESERVERANGE", 6, 17, b->res)) return -1;
  b->res = 0;
  if (b->pmr && unref("PMRUNREFPMR", 6, 7, b->pmr)) return -1;
  b->pmr = 0; return 0;
}

static int do_alloc(void) {
  struct in_ctx ic = {0}; struct out_ctx oc = {0};
  if (br("DEVMEMINTCTXCREATE", 6, 9, &ic, sizeof ic, &oc, sizeof oc, 16)) return -1;
  ctx = oc.ctx; priv = oc.priv;
  char hname[160] = {0}; struct in_hdetail ih = {(uint64_t)(uintptr_t)hname, 0, HEAP_GENERAL, sizeof hname}; struct out_hdetail oh = {0};
  if (br("HEAPCFGHEAPDETAILS", 6, 25, &ih, sizeof ih, &oh, sizeof oh, 32)) return -1;
  printf("heap 1 '%s' base 0x%llx len 0x%llx reserved 0x%llx\n", hname, (unsigned long long)oh.base, (unsigned long long)oh.len, (unsigned long long)oh.reserved);
  if (oh.base != HEAP_BASE || oh.len != HEAP_LEN || oh.reserved != HEAP_RESERVED) return fail("heap layout differs from capture", 0);
  struct in_heap ihc = {ctx, 0, HEAP_GENERAL}; struct out_handle ohc = {0};
  if (br("DEVMEMINTHEAPCREATE", 6, 11, &ihc, sizeof ihc, &ohc, sizeof ohc, 8)) return -1;
  heap = ohc.h;
  if (alloc_buf(&bufs[0], "rawcompute fw1") || alloc_buf(&bufs[1], "rawcompute fw2") || alloc_buf(&bufs[2], "rawcompute stream") || alloc_buf(&bufs[3], "rawcompute dst")) return -1;
  volatile uint32_t *s = bufs[2].cpu, *d = bufs[3].cpu;
  s[0] = 0x12345678; __sync_synchronize();
  if (s[0] != 0x12345678) return fail("stream readback", s[0]);
  s[0] = 0;
  for (uint32_t i = 0; i < DST_SIZE / 4; i++) if (d[i]) return fail("destination not zero", i);
  printf("ok CPU write/readback\n"); return 0;
}
static int do_free(void) {
  for (int i = 3; i >= 0; i--) if (free_buf(&bufs[i])) return -1;
  if (heap && unref("DEVMEMINTHEAPDESTROY", 6, 12, heap)) return -1;
  heap = 0;
  if (ctx && unref("DEVMEMINTCTXDESTROY", 6, 10, ctx)) return -1;
  ctx = 0; return 0;
}

// Read-only diagnostics after the wait; they print but never stop the program.
struct sync_fence_info_s { char obj[32], drv[32]; int32_t status; uint32_t flags; uint64_t ts; };
struct sync_file_info_s { char name[32]; int32_t status; uint32_t flags, num, pad; uint64_t fences; };
_Static_assert(sizeof(struct sync_file_info_s) == 56 && sizeof(struct sync_fence_info_s) == 80, "sync_file uapi");
static void diag(int fence) {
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


struct in_cctx { uint64_t robust, priv, data, fwcmd; int32_t prio; uint32_t data_size, flags, fwcmd_size, deadline_ms, ccb_u88; } P;
struct in_kick { uint64_t deadline_us, cctx, upd_off, upd_val, sync_flags, dmcmd, fence_name, upd_blocks, sync_pmrs;
  int32_t check_fence, export_fence, timeline; uint32_t upd_count, cmd_size, job_ref, workgroups, workitems, pdump, sync_count; } P;
struct out_kick { uint32_t err; int32_t fence; uint32_t int_job_ref; } P;
_Static_assert(sizeof(struct in_cctx) == 56 && sizeof(struct in_kick) == 112 && sizeof(struct out_kick) == 12, "129");

// CAPTURE: RGXCreateComputeContext data (120 bytes, RGX_CONTEXT_DATA_COMP: CDM context-switch PDS registers, then
// checksums). Same in all 7 runs. The values look like PDS heap offsets 0x10330..0x10430, i.e. inside the
// prepared buffer 0xda00010000 (va.bin index 8; inferred).
static const uint32_t cctx_data[30] = {
  0x00010330, 0x00010301, 0x81000083, 0, 0x000103b0, 0x000103a1, 0x80400081, 0, 0x000103f0, 0x000103c0, 0x00010380, 0x00010351,
  0x00010430, 0x00010400};
// CAPTURE: KickCDM FW command (120 bytes, RGXFWIF_CMD_COMPUTE). Same in all 7 runs (also with 2 and 5 workgroups,
// another operation and a buffer offset). Addresses: +0x18 stream, +0x20 VA_FW1, +0x30 VA_FW2 (measured);
// +0x08 0x000d8c00, +0x0c..+0x14 0x20, +0x28 0x01402083, +0x54 1: not explained.
static const uint32_t fw_cmd[30] = {
  0, 0, 0x000d8c00, 0x20, 0x20, 0x20, (uint32_t)VA_STREAM, (uint32_t)(VA_STREAM >> 32), (uint32_t)VA_FW1, (uint32_t)(VA_FW1 >> 32),
  0x01402083, 0, (uint32_t)VA_FW2, (uint32_t)(VA_FW2 >> 32), 0, 0, 0, 0, 0, 0, 0, 1};
// CAPTURE: control stream (0xa0 bytes). Measured: +0x2c = workgroups - 1; +0x04/+0x08/+0x24/+0x28/+0x44/+0x48/
// +0x64/+0x68/+0x84/+0x88 are PDS heap offsets (low bits 2/6/a maybe flags). Not explained: everything else.
static const uint32_t stream_tmpl[40] = {
  0x00000004, 0x0001f002, 0x0001d680, 0, 0, 0, 0x02000001, 0,
  0x00001085, 0x0001d780, 0x0001d700, 0 /* +0x2c workgroups - 1 */, 0, 0, 0x00001000, 0x01f00000,
  0x00000004, 0x0001ee8a, 0x0001ef00, 0, 0, 0, 0x02000001, 0,
  0xc8000002, 0x00019a84, 0x00019b00, 0, 0, 0, 0x10000000, 0,
  0xd8000002, 0x00019a86, 0x00019b00, 0, 0, 0, 0x10000000, 0};

static uint32_t seed(uint32_t i) { i = (i + 1) * 0x9E3779B1u; i ^= i >> 15; i *= 0x85EBCA77u; return i ^ i >> 13; }
static uint32_t expect[1024];
static uint32_t code[64]; static int code_words; // 0 = keep the vendor code from va.bin

// Vendor-prepared buffers, read from va.bin (u64 va, size, flags, data); only those whose index bit is set in MASK.
static struct { uint64_t heap, base; } H[16]; static struct buf X[32]; static int nx, nh;
static uint32_t want = 0xffffff;
static volatile uint32_t *cpu_at(uint64_t va) { for (int i = 0; i < nx; i++) if (X[i].va <= va && va < X[i].va + X[i].size) return (volatile uint32_t *)((uint8_t *)X[i].cpu + (va - X[i].va)); return 0; }
static int make_heaps(void) {
  if (nh) return 0;
  for (uint32_t i = 0; i < 16; i++) { if (i == HEAP_GENERAL) { H[i].heap = heap; H[i].base = HEAP_BASE; nh++; continue; }
    char hname[160] = {0}; struct in_hdetail ih = {(uint64_t)(uintptr_t)hname, 0, i, sizeof hname}; struct out_hdetail oh = {0};
    if (br("HEAPCFGHEAPDETAILS", 6, 25, &ih, sizeof ih, &oh, sizeof oh, 32)) return -1;
    struct in_heap ihc = {ctx, 0, i}; struct out_handle ohc = {0}; if (br("DEVMEMINTHEAPCREATE", 6, 11, &ihc, sizeof ihc, &ohc, sizeof ohc, 8)) return -1;
    H[i].heap = ohc.h; H[i].base = oh.base; nh++; }
  return 0; }
// Allocate one prepared buffer in the heap whose base is the highest one at or below va, and fill it from f.
static int load_rec(FILE *f, uint64_t va, uint64_t size, const char *ann) {
  if (nx == 32) return fail("too many prepared buffers", 0);
  uint64_t best = 0, saved = heap; heap = 0; for (int i = 0; i < 16; i++) if (H[i].base <= va && H[i].base >= best) { best = H[i].base; heap = H[i].heap; }
  struct buf *b = &X[nx++]; *b = (struct buf){va, size, 0x333, 0, 0, 0}; int r = alloc_buf(b, ann); heap = saved; if (r) return -1;
  static uint32_t pg[1024]; volatile uint32_t *d = b->cpu; for (uint64_t k = 0; k < size / 4; k += 1024) { if (fread(pg, 4096, 1, f) != 1) return fail("short prepared-buffer file", 0); for (int j = 0; j < 1024; j++) d[k + j] = pg[j]; }
  return 0; }
static int do_extra(void) {
  if (make_heaps()) return -1;
  FILE *f = fopen("va.bin", "rb"); if (!f) return fail("va.bin", errno);
  uint64_t h[3]; int idx = 0;
  while (fread(h, 8, 3, f) == 3) { int skip = h[0] == VA_AUX || h[0] == VA_STREAM || h[2] != 0x333 || !(want >> idx & 1); idx++;
    if (skip) { fseek(f, (long)h[1], SEEK_CUR); continue; }
    if (load_rec(f, h[0], h[1], "rawcompute extra")) { fclose(f); return -1; }
    printf("diag extra #%d 0x%llx size 0x%llx\n", idx - 1, (unsigned long long)h[0], (unsigned long long)h[1]); }
  fclose(f); return 0; }

// Our own structures (pds.py own). The stream record (flags bit 32) at VA_STREAM is copied into bufs[2]; elsewhere it
// is allocated like the others and the FW command's +0x18 is pointed at it.
static const char *own_path, *own_expect; static uint64_t own_stream;
struct span { uint64_t va, end; const char *what; };
static int overlaps(struct span *s, int n, uint64_t va, uint64_t end, const char *what) {
  for (int i = 0; i < n; i++) if (va < s[i].end && s[i].va < end) {
    fprintf(stderr, "STOP: %s 0x%llx..0x%llx overlaps %s 0x%llx..0x%llx\n", what, (unsigned long long)va, (unsigned long long)end, s[i].what, (unsigned long long)s[i].va, (unsigned long long)s[i].end);
    return 1; }
  return 0; }
// Before the device is opened: read the headers of OWN and of va.bin (MASK), refuse overlaps and bad records.
static int own_precheck(void) {
  static struct span s[80]; int n = 0; uint64_t h[3];
  for (int i = 0; i < 4; i++) s[n++] = (struct span){bufs[i].va, bufs[i].va + bufs[i].size, "rawcompute buffer"};
  FILE *f;
  if (want) { if (!(f = fopen("va.bin", "rb"))) return fail("va.bin", errno);
    int idx = 0; while (fread(h, 8, 3, f) == 3) { int skip = h[0] == VA_AUX || h[0] == VA_STREAM || h[2] != 0x333 || !(want >> idx & 1); idx++;
      fseek(f, (long)h[1], SEEK_CUR); if (skip) continue;
      if (n == 80) { fclose(f); return fail("too many records", 0); }
      s[n++] = (struct span){h[0], h[0] + h[1], "va.bin buffer"}; }
    fclose(f); }
  if (!(f = fopen(own_path, "rb"))) return fail("OWN file", errno);
  int nown = 0, nstream = 0;
  while (fread(h, 8, 3, f) == 3) {
    uint64_t va = h[0], size = h[1], fl = h[2];
    if ((va | size) & 0xfff || !size || size > 0x100000 || (fl & 0xffffffffull) != 0x333 || fl >> 33) { fclose(f); fprintf(stderr, "STOP: OWN record 0x%llx size 0x%llx flags 0x%llx: need page-aligned, <= 1 MiB, flags 0x333 (+bit 32)\n", (unsigned long long)va, (unsigned long long)size, (unsigned long long)fl); return -1; }
    if (fl >> 32) { nstream++; own_stream = va;
      if (va == VA_STREAM) { if (size > bufs[2].size) { fclose(f); return fail("OWN stream larger than the stream buffer", 0); } fseek(f, (long)size, SEEK_CUR); nown++; continue; } }
    if (n == 80 || nown == 24) { fclose(f); return fail("too many records", 0); }
    if (overlaps(s, n, va, va + size, "OWN record")) { fclose(f); return -1; }
    s[n++] = (struct span){va, va + size, "OWN record"}; nown++;
    if (fseek(f, (long)size, SEEK_CUR)) { fclose(f); return fail("short OWN file", 0); } }
  fclose(f);
  if (nstream != 1) return fail("OWN needs exactly one control stream record (flags bit 32)", (uint32_t)nstream);
  if (n - 4 > 32) return fail("va.bin and OWN buffers together exceed 32", (uint32_t)(n - 4));
  printf("ok OWN %d records, stream 0x%llx, no overlap with %d other buffers\n", nown, (unsigned long long)own_stream, n - nown + (own_stream == VA_STREAM));
  return 0; }
static int do_own(void) {
  if (make_heaps()) return -1;
  FILE *f = fopen(own_path, "rb"); if (!f) return fail("OWN file", errno);
  uint64_t h[3];
  while (fread(h, 8, 3, f) == 3) {
    if (h[2] >> 32 && h[0] == VA_STREAM) { // into our stream buffer
      static uint32_t pg[1024]; volatile uint32_t *d = bufs[2].cpu;
      for (uint64_t k = 0; k < h[1] / 4; k += 1024) { if (fread(pg, 4096, 1, f) != 1) { fclose(f); return fail("short OWN file", 0); } for (int j = 0; j < 1024; j++) d[k + j] = pg[j]; }
    } else if (load_rec(f, h[0], h[1], "rawcompute own")) { fclose(f); return -1; }
    printf("diag own 0x%llx size 0x%llx%s\n", (unsigned long long)h[0], (unsigned long long)h[1], h[2] >> 32 ? " (control stream)" : ""); }
  fclose(f); __sync_synchronize(); return 0; }
static int free_extra(void) { for (int i = nx - 1; i >= 0; i--) if (free_buf(&X[i])) return -1;
  nx = 0;
  for (int i = 15; i >= 0; i--) if (nh && i != HEAP_GENERAL && H[i].heap && unref("DEVMEMINTHEAPDESTROY", 6, 12, H[i].heap)) return -1;
  return 0; }

// Put our code in place (only with a CODE file). Checks that the vendor words are where the capture had them.
static int patch_code(void) {
  volatile uint32_t *sh = cpu_at(VA_SHADER), *pd = cpu_at(VA_PDSDATA), *pd2 = cpu_at(VA_PDSDATA2);
  if (!sh || !pd || !pd2) return fail("CODE needs va.bin buffers 14 and 16 in MASK", 0);
  uint32_t start = (uint32_t)((VA_SHADER - 0xe000000000ull) >> 2); // USC code heap base 0xe000000000 (heap details)
  if (pd[4] != start || pd[0] != 0x000924c9u || sh[0] != 0x0e83465bu) return fail("va.bin is not the sub_3_4 capture", pd[4]);
  for (int i = 0; i < 64; i++) sh[i] = code[i];
  // Inferred from 3 lengths (168 -> 0x924c9, 164 -> c8, 160 -> c7): last code word address >> 2. Confirmed with 160, 164, 192 and 216 bytes.
  pd[0] = pd2[0] = start + (uint32_t)code_words - 1;
  __sync_synchronize();
  printf("diag code %d words, PDS end word 0x%08x\n", code_words, pd[0]); return 0;
}

static int do_submit(void) {
  if (code_words && patch_code()) return -1;
  int tl = open("/dev/pvr_sync", O_RDWR | O_CLOEXEC);
  if (tl < 0) return fail("open /dev/pvr_sync", errno);
  char tlname[32] = "TV-rawcompute";
  if (ioctl(tl, SYNC_RENAME_IOCTL, tlname)) { close(tl); return fail("pvr_sync rename", errno); }
  // CAPTURE: priority 1, flags 0, CCB size 0 (default), max deadline 0xffffffff, no framework command
  // (the vendor passes a pointer with size 0).
  uint8_t fw0[16] = {0};
  struct in_cctx ic = {0, priv, (uint64_t)(uintptr_t)cctx_data, (uint64_t)(uintptr_t)fw0, 1, sizeof cctx_data, 0, 0, 0xffffffffu, 0};
  struct out_handle oc = {0};
  if (br("RGXCREATECOMPUTECONTEXT", 129, 0, &ic, sizeof ic, &oc, sizeof oc, 8)) { close(tl); return -1; }
  uint64_t cctx = oc.h;

  volatile uint32_t *s = bufs[2].cpu, *d = bufs[3].cpu;
  uint32_t fw[30]; memcpy(fw, fw_cmd, sizeof fw);
  if (own_path) { fw[6] = (uint32_t)own_stream; fw[7] = (uint32_t)(own_stream >> 32); // stream from OWN, stream_tmpl unused
    printf("diag FW command +0x18 = 0x%llx (OWN stream)\n", (unsigned long long)own_stream); }
  else for (int i = 0; i < 40; i++) s[i] = stream_tmpl[i];
  for (uint32_t i = 0; i < 1024; i++) d[i] = seed(i);
  __sync_synchronize();
  char fence_name[32] = "Compute dispatch"; uint32_t dummy_flags[1] = {0};
  struct in_kick ik = {0, cctx, 0, 0, (uint64_t)(uintptr_t)dummy_flags, (uint64_t)(uintptr_t)fw, (uint64_t)(uintptr_t)fence_name, 0, 0,
                       -1, -1, tl, 0, sizeof fw, 1 /* CAPTURE job ref */, 0, 0 /* CAPTURE: workgroups/items 0 */, 0, 0};
  struct out_kick ok = {0, -1, 0};
  double t0 = now();
  if (br("RGXKICKCDM", 129, 8, &ik, sizeof ik, &ok, sizeof ok, 0)) { close(tl); return -1; }
  struct pollfd pf = {ok.fence, POLLIN, 0};
  double t1 = now(); int p0 = poll(&pf, 1, 0); int pr = p0 == 1 ? 1 : poll(&pf, 1, 2000); double t2 = now();
  printf("diag submit %.0f us, already signalled %d, wait %.0f us, int job ref 0x%x\n", t1 - t0, p0, t2 - t1, ok.int_job_ref);
  diag(ok.fence);
  close(ok.fence);
  if (pr != 1) {
    fprintf(stderr, "STOP: fence not signalled after 2 s (poll %d errno %d). Not freeing; exiting.\n", pr, errno);
    close(tl); return -2;
  }
  // Fence OK proves nothing (see rawfill): check every word.
  uint32_t good = 0, dirty = 0; int first = -1;
  for (uint32_t i = 0; i < 1024; i++) { if (d[i] == expect[i]) good++; else if (first < 0) first = (int)i; }
  for (uint32_t i = 1024; i < DST_SIZE / 4; i++) dirty += d[i] != 0;
  if (first >= 0) printf("FIRST WRONG v[%d] = %08x expected %08x\n", first, d[first], expect[first]);
  printf("RESULT words=%u expected=1024 written_outside=%u unchanged_t=%u\n", good, dirty, d[256] == seed(256));
  for (int k = 0; k < 2; k++) { volatile uint32_t *m = bufs[k].cpu; int n = 0; for (uint32_t i = 0; i < 1024; i++) if (m[i]) { if (n++ < 16) printf("diag fw%d +0x%x = %08x\n", k + 1, i * 4, m[i]); } printf("diag fw%d nonzero words %d\n", k + 1, n); }
  int r = unref("RGXDESTROYCOMPUTECONTEXT", 129, 1, cctx);
  close(tl);
  return r ? -1 : (good == 1024 && !dirty ? 0 : -1);
}

static int read_expect(const char *path) {
  FILE *f = fopen(path, "r"); if (!f) return fail("EXPECT file", errno);
  for (int i = 0; i < 1024; i++) if (fscanf(f, "%x", &expect[i]) != 1) { fclose(f); return fail("EXPECT needs 1024 hex words", (uint32_t)i); }
  fclose(f); return 0; }
static void vendor_expect(void) { // vendor sub_3_4: v[256+b] = r3 - r4, v[288+32k+b] = rk * (4097 + 34k), the rest unchanged (measured 7 of 7 runs)
  for (uint32_t i = 0; i < 1024; i++) expect[i] = seed(i);
  for (uint32_t b = 0; b < 32; b++) { expect[256 + b] = seed(96 + b) - seed(128 + b);
    for (uint32_t k = 0; k < 8; k++) expect[288 + 32 * k + b] = seed(32 * k + b) * (4097 + 34 * k); } }
static int load_inputs(int argc, char **argv) {
  if (own_path) { // --submit-own OWN [MASK [EXPECT]]
    if (own_expect) return read_expect(own_expect);
    vendor_expect(); return 0; }
  if (argc > 4) {
    FILE *f = fopen(argv[3], "rb"); if (!f) return fail("CODE file", errno);
    size_t n = fread(code, 1, sizeof code, f); fclose(f);
    if (n != sizeof code) return fail("CODE must be 256 bytes (asm.py output)", (uint32_t)n);
    for (int i = 0; i < 64; i++) if (code[i]) code_words = i + 1;
    if (code_words < 2 || !(code[code_words - 1] >> 31)) return fail("CODE does not end with a group end (bit 31)", (uint32_t)code_words);
    if (read_expect(argv[4])) return -1;
  } else if (argc > 3) return fail("give both CODE and EXPECT", 0);
  else vendor_expect();
  return 0;
}

int main(int argc, char **argv) {
  int stage = argc > 1 ? (!strcmp(argv[1], "--connect") ? 1 : !strcmp(argv[1], "--alloc") ? 2 : !strcmp(argv[1], "--submit") ? 3 : 0) : 0;
  int own = argc > 2 && (!strcmp(argv[1], "--submit-own") || !strcmp(argv[1], "--check-own"));
  if (own) {
    own_path = argv[2]; stage = argv[1][2] == 's' ? 3 : 0;
    if (argc > 5 || (stage == 0 && argc > 4)) { fprintf(stderr, "usage: rawcompute --submit-own OWN [MASK [EXPECT]] | --check-own OWN [MASK]\n"); return 2; }
    if (argc > 3) want = (uint32_t)strtoul(argv[3], 0, 0);
    own_expect = argc > 4 ? argv[4] : 0;
    if (own_precheck()) return 1;
    if (!stage) { printf("DONE\n"); return 0; }
  }
  if (!stage) { fprintf(stderr, "usage: rawcompute --connect | --alloc [MASK] | --submit [MASK [CODE EXPECT]] | --submit-own OWN [MASK [EXPECT]] | --check-own OWN [MASK]\n"); return 2; }
  if (!own && argc > 2) want = (uint32_t)strtoul(argv[2], 0, 0);
  if (load_inputs(argc, argv)) return 1;
  fd = open("/dev/dri/renderD128", O_RDWR | O_CLOEXEC);
  if (fd < 0) { fprintf(stderr, "STOP: open renderD128 errno %d\n", errno); return 1; }
  int r = do_connect();
  if (!r && stage >= 2) r = do_alloc();
  if (!r && stage >= 2 && want) r = do_extra();
  if (!r && own_path) r = do_own();
  if (!r && stage >= 3) r = do_submit();
  if (r) { close(fd); printf("FAILED\n"); return 1; }
  if (stage >= 2 && (want || own_path) && free_extra()) r = -1;
  if (stage >= 2 && !r && do_free()) r = -1;
  if (!r && do_disconnect()) r = -1;
  close(fd);
  printf(r ? "FAILED\n" : "DONE\n");
  return r ? 1 : 0;
}
