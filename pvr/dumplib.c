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
void pvr_dump(void) { dump(); }
