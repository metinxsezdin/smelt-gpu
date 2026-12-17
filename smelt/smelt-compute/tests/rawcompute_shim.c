// Test-only harness: pvr/rawcompute.c unchanged, with open/ioctl/mmap/munmap/poll/close replaced by fakes, so it
// runs on the host without a driver. It prints every bridge packet as rawtri --dry does (PKT g.f out=N IN=hex,
// fake handles as smelt_kmd::Recorder hands them out), the context data (CTX), the FW command (FWCMD) and every
// CPU-mapped buffer at the kick (MEM va hex). Built by tests/rawcompute.rs with cc; never on the phone.
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

static uint64_t fake_next = 0x100;
static struct { uint64_t pmr, va, size; void *p; } fake_maps[64];
static uint64_t fake_pmr_va[512][2];
static int fake_npv;
static const uint64_t fake_heap_bases[16] = {0x8000, 0x8000000000, 0xb800000000, 0xda00000000, 0xe000000000, 0xe900000000,
  0xeb00000000, 0xec00000000, 0xec40000000, 0xed00000000, 0xee00000000, 0xef00000000, 0xf000000000, 0xf200000000,
  0xfa00000000, 0xfa40000000};

static void hex(const char *tag, uint64_t va, const void *p, uint64_t n) {
  if (va != ~0ull) printf("%s %llx ", tag, (unsigned long long)va); else printf("%s ", tag);
  for (uint64_t i = 0; i < n; i++) printf("%02x", ((const uint8_t *)p)[i]);
  printf("\n");
}
static uint64_t get64(const void *p, int off) { uint64_t v; memcpy(&v, (const uint8_t *)p + off, 8); return v; }
static uint32_t get32(const void *p, int off) { uint32_t v; memcpy(&v, (const uint8_t *)p + off, 4); return v; }
static void put64(void *p, int off, uint64_t v) { memcpy((uint8_t *)p + off, &v, 8); }

// eError offsets of the calls rawcompute makes (smelt_kmd::abi); handles fill every 8 bytes before it.
static int fake_err_off(uint32_t g, uint32_t f) {
  if (g == 1 && f == 0) return 8;
  if (g == 6 && f == 9) return 16;
  if (g == 6 && f == 25) return 32;
  if ((g == 6 && (f == 11 || f == 16)) || (g == 129 && f == 0)) return 8;
  return 0;
}

static int fake_open(const char *path, int flags, ...) { (void)flags; return strcmp(path, "/dev/pvr_sync") ? 3 : 4; }
static int fake_close(int fd) { (void)fd; return 0; }
static int fake_poll(struct pollfd *p, nfds_t n, int t) { (void)t; for (nfds_t i = 0; i < n; i++) p[i].revents = POLLIN; return (int)n; }
static void *fake_mmap(void *a, size_t len, int prot, int fl, int fd, off_t off) {
  (void)a; (void)prot; (void)fl; (void)fd;
  void *p = calloc(1, len); uint64_t pmr = (uint64_t)off >> 12, va = 0;
  for (int i = 0; i < fake_npv; i++) if (fake_pmr_va[i][0] == pmr) va = fake_pmr_va[i][1];
  for (int i = 0; i < 64; i++) if (!fake_maps[i].p) { fake_maps[i].pmr = pmr; fake_maps[i].va = va; fake_maps[i].size = len; fake_maps[i].p = p; break; }
  return p;
}
static int fake_munmap(void *p, size_t len) { (void)len; for (int i = 0; i < 64; i++) if (fake_maps[i].p == p) fake_maps[i].p = 0; free(p); return 0; }

struct fake_cmd { uint32_t group, func; uint64_t in, out; uint32_t in_size, out_size; };
static int fake_ioctl(int fd, unsigned long req, ...) {
  va_list ap; va_start(ap, req); void *arg = va_arg(ap, void *); va_end(ap); (void)fd;
  if (req == 0xc0406400u) { // DRM_VERSION
    int32_t v[3] = {0x1a, 1, 6967606}; memcpy(arg, v, 12); put64(arg, 16, 3); return 0; }
  if (req == 0x40206441u) return 0; // pvr_sync rename
  if (req != 0xc0206440u) { errno = ENOTTY; return -1; } // SYNC_IOC_FILE_INFO etc.
  struct fake_cmd *c = arg; uint8_t *in = (uint8_t *)(uintptr_t)c->in, *out = (uint8_t *)(uintptr_t)c->out;
  printf("PKT %u.%u out=%u IN=", c->group, c->func, c->out_size);
  for (uint32_t i = 0; i < c->in_size; i++) printf("%02x", in[i]);
  printf("\n");
  memset(out, 0, c->out_size);
  int eo = fake_err_off(c->group, c->func);
  if (c->group == 6 && c->func == 8) put64(out, 8, ++fake_next);
  else for (int i = 0; i + 8 <= eo; i += 8) put64(out, i, ++fake_next);
  if (c->group == 1 && c->func == 0) put64(out, 0, 0x470002099004bcull);
  if (c->group == 6 && c->func == 25) {
    uint32_t idx = get32(in, 12) & 15; put64(out, 0, fake_heap_bases[idx]);
    put64(out, 8, idx == 1 ? 0x2000000000ull : (idx < 15 ? fake_heap_bases[idx + 1] : fake_heap_bases[idx] + 0x40000000) - fake_heap_bases[idx]);
    put64(out, 16, idx == 1 ? 0x20000 : 0); }
  if (c->group == 6 && c->func == 16 && fake_npv < 512) { fake_pmr_va[fake_npv][0] = get64(in, 32); fake_pmr_va[fake_npv++][1] = get64(in, 0); }
  if (c->group == 129 && c->func == 0) hex("CTX", ~0ull, (void *)(uintptr_t)get64(in, 16), get32(in, 36));
  if (c->group == 129 && c->func == 8) {
    hex("FWCMD", ~0ull, (void *)(uintptr_t)get64(in, 40), get32(in, 88));
    for (int i = 0; i < 64; i++) if (fake_maps[i].p) hex("MEM", fake_maps[i].va, fake_maps[i].p, fake_maps[i].size); }
  return 0;
}

#define open fake_open
#define close fake_close
#define poll fake_poll
#define mmap fake_mmap
#define munmap fake_munmap
#define ioctl fake_ioctl
#include "rawcompute.c"
