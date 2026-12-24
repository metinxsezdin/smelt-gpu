// vastop.so: LD_PRELOAD for a captri build that stops before its render submit (learncap.c, lines "p"). Remembers the GPU buffers
// that the driver maps (bridge call 6.16, as vadump_gfx.c) and writes them when the program calls pvr_dump(), in the
// .va.ta3d format of vadump_gfx.c; runs of 4 or more zero pages are left out (one record per piece). It issues no ioctl of its own and changes none.
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <unistd.h>
struct cmd { uint32_t g, f; uint64_t in, out; uint32_t is, os; };
static struct { uint64_t va, fl, len, heap, pmr; } M[512];
static int n, dfd = -1;
int ioctl(int fd, int req, ...) {
  va_list ap; va_start(ap, req); void *a = va_arg(ap, void *); va_end(ap);
  struct cmd x = {0}; int b = (uint32_t)req == 0xc0206440u; if (b) memcpy(&x, a, sizeof x);
  int r = (int)syscall(__NR_ioctl, fd, req, a);
  if (b && x.g == 6 && x.f == 16 && n < 512) { memcpy(&M[n++], (void *)(uintptr_t)x.in, 40); dfd = fd; }
  return r;
}
void pvr_dump(void) {
  char p[600]; snprintf(p, sizeof p, "%s.ta3d", getenv("VADUMP") ? getenv("VADUMP") : "o/none"); static uint32_t pg[1024];
  int o = open(p, O_WRONLY | O_CREAT | O_TRUNC, 0644); if (o < 0) return;
  const char *most = getenv("VASTOP_MOST");           // larger buffers are left out
  for (int i = 0; i < n; i++) { if (!(M[i].fl & 0x10) || (most && M[i].len > strtoull(most, 0, 0))) continue;
    volatile uint32_t *q = mmap(0, M[i].len, PROT_READ, MAP_SHARED, dfd, (off_t)(M[i].pmr << 12)); if (q == MAP_FAILED) continue;
    uint64_t np = M[i].len / 4096, k = 0;
    while (k < np) { // [k, e): a piece without 4 zero pages in a row
      uint64_t e = k, z = 0; while (e < np && z < 4) { int nz = 0; for (int j = 0; j < 1024 && !nz; j++) nz = q[1024 * e + j] != 0; z = nz ? 0 : z + 1; e++; }
      uint64_t end = e - z; if (end > k) { uint64_t h[3] = {M[i].va + 4096 * k, 4096 * (end - k), M[i].fl}; if (write(o, h, 24) != 24) break;
        for (uint64_t p2 = k; p2 < end; p2++) { for (int j = 0; j < 1024; j++) pg[j] = q[1024 * p2 + j]; if (write(o, pg, 4096) != 4096) break; } }
      k = e; }
    munmap((void *)(uintptr_t)q, M[i].len); }
  close(o);
}
