// LD_PRELOAD logger for our own test process: records pvrsrvkm bridge calls (DRM command 0x40).
#define _GNU_SOURCE
#include <errno.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <fcntl.h>
#include <stdlib.h>
#include <sys/uio.h>
struct pvr_cmd { uint32_t group, func; uint64_t in, out; uint32_t in_size, out_size; }; // public pvr_drm.h layout
static void put(const char *s, int n) { syscall(__NR_write, 2, s, n); }
static int rd(uint64_t a, void *o, size_t n) { // safe read: fails instead of faulting
  struct iovec l = {o, n}, r = {(void *)a, n}; return process_vm_readv(getpid(), &l, 1, &r, 1, 0) == (ssize_t)n;
}
static void follow(uint64_t a, int depth, int off) {
  uint8_t m[256]; a &= 0x00ffffffffffffffull; if (a < 0x10000 || !rd(a, m, sizeof m)) return;
  char b[700]; int n = snprintf(b, sizeof b, "PTR d%d +%d ", depth, off);
  for (int i = 0; i < 256; i++) n += snprintf(b + n, sizeof b - n, "%02x", m[i]);
  b[n++] = '\n'; put(b, n);
  if (depth < 2) for (int i = 0; i < 64; i += 8) { uint64_t q; memcpy(&q, m + i, 8); follow(q, depth + 1, i); }
}
static void dump(void) { // every GPU-shared mapping of this process, as "addr size" records
  FILE *f = fopen("/proc/self/maps", "r"); int o = open(getenv("PVRDUMP"), O_WRONLY | O_CREAT | O_TRUNC, 0644); char l[600]; static uint8_t pg[4096];
  while (f && fgets(l, sizeof l, f)) { uint64_t a, e; char pr[8];
    if (sscanf(l, "%lx-%lx %7s", &a, &e, pr) != 3 || pr[0] != 'r' || !(strstr(l, "renderD") || strstr(l, "dmabuf"))) continue;
    uint64_t h[2] = {a, e - a > (4u << 20) ? (4u << 20) : e - a}; write(o, h, 16);
    for (uint64_t i = 0; i < h[1]; i += 4096) { for (int k = 0; k < 1024; k++) ((uint32_t *)pg)[k] = ((volatile uint32_t *)(a + i))[k]; write(o, pg, 4096); } }
  if (f) fclose(f); close(o);
}
static void patch(void) { // our own command only: same header and the known fill value at +0x58
  FILE *f = fopen("/proc/self/maps", "r"); char l[600]; uint32_t from = strtoul(getenv("PVRFROM"), 0, 0), to = strtoul(getenv("PVRTO"), 0, 0); int n = 0;
  while (f && fgets(l, sizeof l, f)) { uint64_t a, e; char pr[8];
    if (sscanf(l, "%lx-%lx %7s", &a, &e, pr) != 3 || pr[0] != 'r' || pr[1] != 'w' || !strstr(l, "renderD") || e - a != 128 * 1024) continue;
    volatile uint32_t *w = (volatile uint32_t *)a; if (w[0] == 0x2000000f && w[0x58 / 4] == from) { w[0x58 / 4] = to; n++; } }
  if (f) fclose(f); __sync_synchronize(); char b[40]; put(b, snprintf(b, sizeof b, "PATCHED %d\n", n));
}
int ioctl(int fd, int req, ...) {
  va_list ap; va_start(ap, req); void *arg = va_arg(ap, void *); va_end(ap);
  uint32_t r = (uint32_t)req; int type = (r >> 8) & 0xff, nr = r & 0xff, size = (r >> 16) & 0x3fff;
  struct pvr_cmd c; int bridge = type == 'd' && nr == 0x40 && size == sizeof c;
  if (bridge) memcpy(&c, arg, sizeof c);
  if (bridge && c.group == 137 && c.func == 4) { put("SUBMIT\n", 7); patch(); for (uint32_t i = 0; i + 8 <= c.in_size; i += 8) { uint64_t q; memcpy(&q, (uint8_t *)c.in + i, 8); follow(q, 1, i); } }
  long ret = syscall(__NR_ioctl, fd, req, arg); int e = errno;
  if (type == 'd') {
    char b[2300]; int n;
    if (!bridge) n = snprintf(b, sizeof b, "DRM nr=0x%02x size=%d ret=%ld\n", nr, size, ret);
    else {
      n = snprintf(b, sizeof b, "BR %u.%u in=%u out=%u ret=%ld data=", c.group, c.func, c.in_size, c.out_size, ret);
      for (uint32_t i = 0; i < c.in_size && i < 128; i++) n += snprintf(b + n, sizeof b - n, "%02x", ((uint8_t *)c.in)[i]);
      b[n++] = '\n';
    }
    put(b, n);
  }
  errno = e; return (int)ret;
}
