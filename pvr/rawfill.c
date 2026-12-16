// rawfill: one 4 KiB transfer (TDM) fill submitted through the pvrsrvkm bridge, without the vendor
// Vulkan libraries. Kernel driver build 26.1.6967606 only (checked before anything else).
//
//   rawfill --connect                 DRM version, connect, alignment check, disconnect
//   rawfill --alloc [VALUE [MASK]]    plus memory context, heaps, buffers, CPU write/readback, free
//   rawfill --submit [VALUE [MASK]]   plus transfer context, one submit, wait (2 s), check, free
//
// MASK chooses vendor-prepared buffers from ./va.bin (made by vadump.c, by index). Default 0x140 = the two the
// fill needs: 0xe000210000 (USC code heap) and 0xda00010000 (PDS heap). va.bin holds vendor shader code: do not commit it.
// WORKS since 2026-12-17 (see HANDOVER.md). Run only with iOS shut down. Stops at the first error, never retries.
// Struct layouts: TI ti-img-rogue-driver, branch linuxws/wrynose/k6.18/26.1.6967606,
// generated/volcanic/*/common_*_bridge.h. Values marked CAPTURE are copied from a fulllog.c capture, not explained.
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
#define VA_AUX 0x8000022000ull      // 4 KiB, its address is at +0x08 of the FW command (purpose unknown)
#define VA_STREAM 0x8000470000ull   // 128 KiB, the fill control stream, +0x18 of the FW command
#define VA_DST 0x800036f000ull      // destination
#define DST_SIZE 0x10000u           // 64 KiB: the fill writes 4 KiB, the rest must stay zero
#define FILL_BYTES 4096u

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
// The vendor uses ZERO_ON_ALLOC (bit 31) on the aux buffer; GPU r/w = bits 0-1, CPU r/w = bits 4-5.
static struct buf bufs[3] = {
  {VA_AUX, 0x1000, 0x80000033ull, 0, 0, 0},     // CAPTURE flags (alloc 0x80000033, map 0x33); not CPU-mapped by the vendor
  {VA_STREAM, 0x20000, 0x331, 0, 0, 0},         // CAPTURE flags 0x331
  {VA_DST, DST_SIZE, 0x80000033ull, 0, 0, 0},   // ours: vendor used 0x2900000000000033 via 6.31+6.33 (sparse style); we use 6.8+6.16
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
  if (alloc_buf(&bufs[0], "rawfill aux") || alloc_buf(&bufs[1], "rawfill stream") || alloc_buf(&bufs[2], "rawfill dst")) return -1;
  volatile uint32_t *s = bufs[1].cpu, *d = bufs[2].cpu;
  s[0] = 0x12345678; __sync_synchronize();
  if (s[0] != 0x12345678) return fail("stream readback", s[0]);
  s[0] = 0;
  for (uint32_t i = 0; i < DST_SIZE / 4; i++) if (d[i]) return fail("destination not zero", i);
  printf("ok CPU write/readback\n"); return 0;
}
static int do_free(void) {
  for (int i = 2; i >= 0; i--) if (free_buf(&bufs[i])) return -1;
  if (heap && unref("DEVMEMINTHEAPDESTROY", 6, 12, heap)) return -1;
  heap = 0;
  if (ctx && unref("DEVMEMINTCTXDESTROY", 6, 10, ctx)) return -1;
  ctx = 0; return 0;
}

// Fill control stream (27 words) at VA_STREAM. Measured meaning:
//   +0x58 fill value; +0x34 low 32 bits of the destination; +0x0c/+0x24/+0x54 = 0x1f for 4 KiB and
//   0x3f for 8 KiB (rows - 1, 32 rows of 128 bytes for 4 KiB). Inferred: +0x38 low byte 0x80 = address
//   bits 32-39. Everything else CAPTURE (same in all 6 runs, not explained).
static const uint32_t stream_tmpl[27] = {
  0x2000000f, 0x002da100, 0, 0x1f, 0x1f, 0, 0x1f, 0x002da100, 0, 0x1f, 0x00640000, 0, 0x1f,
  0 /* +0x34 dst low */, 0x00168080, 2, 0, 0x00168000, 6, 0x5c000000, 0x1f, 0x1f, 0 /* +0x58 value */, 0, 0, 0, 8};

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

static int do_submit(uint32_t value) {
  int tl = open("/dev/pvr_sync", O_RDWR | O_CLOEXEC);
  if (tl < 0) return fail("open /dev/pvr_sync", errno);
  char tlname[32] = "TV-rawfill";            // the vendor names it "TV-<prog>-<pid>"; only a name
  if (ioctl(tl, SYNC_RENAME_IOCTL, tlname)) { close(tl); return fail("pvr_sync rename", errno); }
  // CAPTURE: priority 1, context flags 4, CCB size 0x10 (packed U8.8), max deadline 0xffffffff, no framework command.
  uint8_t fw0[16] = {0};
  struct in_tctx it = {0, priv, (uint64_t)(uintptr_t)fw0, 1, 4, 0, 0xffffffffu, 0x10}; struct out_handle ot = {0};
  if (br("RGXTDMCREATETRANSFERCONTEXT", 137, 0, &it, sizeof it, &ot, sizeof ot, 8)) { close(tl); return -1; }
  uint64_t tctx = ot.h;

  volatile uint32_t *s = bufs[1].cpu;
  for (int i = 0; i < 27; i++) s[i] = stream_tmpl[i];
  s[0x34 / 4] = (uint32_t)VA_DST; s[0x58 / 4] = value;
  __sync_synchronize();
  // FW command (56 bytes, RGXFWIF_CMDTDM per the alignment table; layout not public).
  // Addresses at +0x08 and +0x18 match our buffers; the rest is CAPTURE.
  uint32_t fw[14] = {0, 0, (uint32_t)VA_AUX, (uint32_t)(VA_AUX >> 32), 0x20, 0x20, (uint32_t)VA_STREAM, (uint32_t)(VA_STREAM >> 32),
                     0x100c0001, 0x000100a0, 0x00010080, 0, 0, 0};
  char fence_name[32] = "TDM";
  struct in_submit is = {0, tctx, 0, 0, 0, (uint64_t)(uintptr_t)fw, (uint64_t)(uintptr_t)fence_name, 0, 0,
                         -1, -1, tl, 0, 0, 0, sizeof fw, 1 /* CAPTURE job ref */, 0x40000000 /* CAPTURE pdump flags */, 0};
  struct out_submit os = {0, -1};
  double t0 = now();
  if (br("RGXTDMSUBMITTRANSFER2", 137, 4, &is, sizeof is, &os, sizeof os, 0)) { close(tl); return -1; }
  struct pollfd pf = {os.fence, POLLIN, 0};
  double t1 = now(); int p0 = poll(&pf, 1, 0); int pr = p0 == 1 ? 1 : poll(&pf, 1, 2000); double t2 = now();
  printf("diag submit %.0f us, already signalled %d, wait %.0f us\n", t1 - t0, p0, t2 - t1);
  diag(os.fence);
  close(os.fence);
  if (pr != 1) {
    // Do not free memory the GPU may still use; closing the render node lets the kernel clean up.
    fprintf(stderr, "STOP: fence not signalled after 2 s (poll %d errno %d). Not freeing; exiting.\n", pr, errno);
    close(tl); return -2;
  }
  volatile uint32_t *d = bufs[2].cpu; uint32_t good = 0, dirty = 0;
  for (uint32_t i = 0; i < FILL_BYTES / 4; i++) good += d[i] == value;
  for (uint32_t i = FILL_BYTES / 4; i < DST_SIZE / 4; i++) dirty += d[i] != 0;
  printf("RESULT words=%u expected=%u written_outside=%u\n", good, FILL_BYTES / 4, dirty);
  for (int k = 0; k < 3; k++) { volatile uint32_t *m = bufs[k].cpu; int n = 0; for (uint32_t i = 0; i < bufs[k].size / 4; i++) if (m[i] != (k == 1 && i < 27 ? (i == 13 ? (uint32_t)VA_DST : i == 22 ? value : stream_tmpl[i]) : 0)) { if (n++ < 24) printf("diag buf %d +0x%x = %08x\n", k, i * 4, m[i]); } printf("diag buf %d changed words %d\n", k, n); }
  int r = unref("RGXTDMDESTROYTRANSFERCONTEXT", 137, 1, tctx);
  close(tl);
  return r ? -1 : (good == FILL_BYTES / 4 && !dirty ? 0 : -1);
}

// EXTRA: buffers the vendor prepared, read from VA file (u64 va, size, flags, data); only those whose index bit is set in argv[3].
static struct { uint64_t heap, base; } H[16]; static struct buf X[32]; static int nx, nh;
static uint32_t want = 0x140;
static int do_extra(void) {
  for (uint32_t i = 0; i < 16; i++) { if (i == HEAP_GENERAL) { H[i].heap = heap; H[i].base = HEAP_BASE; nh++; continue; }
    char hname[160] = {0}; struct in_hdetail ih = {(uint64_t)(uintptr_t)hname, 0, i, sizeof hname}; struct out_hdetail oh = {0};
    if (br("HEAPCFGHEAPDETAILS", 6, 25, &ih, sizeof ih, &oh, sizeof oh, 32)) return -1;
    struct in_heap ihc = {ctx, 0, i}; struct out_handle ohc = {0}; if (br("DEVMEMINTHEAPCREATE", 6, 11, &ihc, sizeof ihc, &ohc, sizeof ohc, 8)) return -1;
    H[i].heap = ohc.h; H[i].base = oh.base; nh++; }
  FILE *f = fopen("va.bin", "rb"); if (!f) return fail("va.bin", errno);
  uint64_t h[3]; int idx = 0; uint64_t saved = heap;
  while (fread(h, 8, 3, f) == 3) { int skip = h[0] == VA_AUX || h[0] == VA_STREAM || h[2] != 0x333 || !(want >> idx & 1); idx++;
    if (skip) { fseek(f, (long)h[1], SEEK_CUR); continue; }
    uint64_t best = 0; heap = 0; for (int i = 0; i < 16; i++) if (H[i].base <= h[0] && H[i].base >= best) { best = H[i].base; heap = H[i].heap; }
    struct buf *b = &X[nx++]; *b = (struct buf){h[0], h[1], 0x333, 0, 0, 0}; int r = alloc_buf(b, "rawfill extra"); heap = saved; if (r) return -1;
    static uint32_t pg[1024]; volatile uint32_t *d = b->cpu; for (uint64_t k = 0; k < h[1] / 4; k += 1024) { if (fread(pg, 4096, 1, f) != 1) return fail("short va.bin", 0); for (int j = 0; j < 1024; j++) d[k + j] = pg[j]; }
    printf("diag extra #%d 0x%llx size 0x%llx\n", idx - 1, (unsigned long long)h[0], (unsigned long long)h[1]); }
  fclose(f); return 0; }
static int free_extra(void) { for (int i = nx - 1; i >= 0; i--) if (free_buf(&X[i])) return -1;
  for (int i = 15; i >= 0; i--) if (nh && i != HEAP_GENERAL && H[i].heap && unref("DEVMEMINTHEAPDESTROY", 6, 12, H[i].heap)) return -1;
  return 0; }

int main(int argc, char **argv) {
  int stage = argc > 1 ? (!strcmp(argv[1], "--connect") ? 1 : !strcmp(argv[1], "--alloc") ? 2 : !strcmp(argv[1], "--submit") ? 3 : 0) : 0;
  if (!stage) { fprintf(stderr, "usage: rawfill --connect | --alloc | --submit [VALUE]\n"); return 2; }
  uint32_t value = argc > 2 ? (uint32_t)strtoul(argv[2], 0, 0) : 0x11223344u;
  fd = open("/dev/dri/renderD128", O_RDWR | O_CLOEXEC);
  if (fd < 0) { fprintf(stderr, "STOP: open renderD128 errno %d\n", errno); return 1; }
  int r = do_connect();
  if (!r && stage >= 2) r = do_alloc();
  if (argc > 3) want = (uint32_t)strtoul(argv[3], 0, 0);
  if (!r && stage >= 2 && want) r = do_extra();
  if (!r && stage >= 3) r = do_submit(value);
  if (r) {
    // Stop at the first error: no further bridge calls. Closing the render node makes the kernel
    // release everything this connection still holds (and wait for the GPU if it is busy).
    close(fd); printf("FAILED\n"); return 1;
  }
  if (stage >= 2 && want && free_extra()) r = -1;
  if (stage >= 2 && !r && do_free()) r = -1;
  if (!r && do_disconnect()) r = -1;
  close(fd);
  printf(r ? "FAILED\n" : "DONE\n");
  return r ? 1 : 0;
}
