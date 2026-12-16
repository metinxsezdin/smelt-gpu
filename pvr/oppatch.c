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
void pvr_dump(void) { // our own shader: swap the 8 operation bytes of "x + K" for those of "x & K"
  static const uint8_t pre[60] = {240,66,0,80,13,173,208,1,152,12,12,4,128,0,0,128,48,44,92,32,21,32,152,1,153,10,12,132,78,137,5,0,30,26,16,48,192,3,128,0,4,0,0,131,240,78,128,0,8,44,144,3,184,14,12,4,0,16,0,128}, from[8] = {112,76,144,96,16,0,144,129}, to[8] = {120,184,1,32,32,8,166,165};
  FILE *f = fopen("/proc/self/maps", "r"); char l[600]; int n = 0;
  while (f && fgets(l, sizeof l, f)) { uint64_t a, e; char pr[8];
    if (sscanf(l, "%lx-%lx %7s", &a, &e, pr) != 3 || pr[0] != 'r' || pr[1] != 'w' || !strstr(l, "renderD") || e - a != 16 * 1024) continue;
    for (uint64_t o = 0; o + 68 <= e - a; o += 16) { volatile uint8_t *p = (volatile uint8_t *)(a + o); int k = 0;
      while (k < 60 && p[k] == pre[k]) k++; if (k < 60) continue; while (k < 68 && p[k] == from[k - 60]) k++; if (k < 68) continue;
      for (k = 0; k < 8; k++) p[60 + k] = to[k]; n++; } }
  if (f) fclose(f); __sync_synchronize(); char b[40]; put(b, snprintf(b, sizeof b, "SWAPPED %d\n", n));
}
