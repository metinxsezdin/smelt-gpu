// vadump_gfx.c = vadump.c plus a dump at 130.10 RGXKickTA3D2 (render submit) to $VADUMP.ta3d, so the
// later copy submit cannot overwrite it; up to 512 mappings. 137.4 and 129.8 unchanged (to $VADUMP). Use with captri.
// LD_PRELOAD for fill3 / capcomp: at submit 137.4 or 129.8 (KickCDM) writes every CPU-readable GPU buffer mapped with 6.16 to $VADUMP as u64 va, size, flags, data.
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
struct c { uint32_t g, f; uint64_t in, out; uint32_t is, os; };
static struct { uint64_t va, fl, len, heap, pmr; } M[512]; static int n;
int ioctl(int fd, int req, ...) { va_list ap; va_start(ap, req); void *a = va_arg(ap, void *); va_end(ap); struct c x = {0}; int b = (uint32_t)req == 0xc0206440u; if (b) memcpy(&x, a, sizeof x);
  if (b && ((x.g == 137 && x.f == 4) || (x.g == 129 && x.f == 8) || (x.g == 130 && x.f == 10))) { char vn[512]; snprintf(vn, sizeof vn, "%s%s", getenv("VADUMP"), x.g == 130 ? ".ta3d" : ""); int o = open(vn, O_WRONLY | O_CREAT | O_TRUNC, 0644); static uint32_t pg[1024];
    for (int i = 0; i < n; i++) if (!(M[i].fl & 0x10)) fprintf(stderr, "NOREAD va 0x%lx len 0x%lx flags 0x%lx\n", (long)M[i].va, (long)M[i].len, (long)M[i].fl);
      else { volatile uint32_t *p = mmap(0, M[i].len, PROT_READ, MAP_SHARED, fd, M[i].pmr << 12); if (p == MAP_FAILED) { printf("no map %lx\n", (long)M[i].va); continue; }
      uint64_t h[3] = {M[i].va, M[i].len, M[i].fl}; write(o, h, 24);
      for (uint64_t k = 0; k < M[i].len / 4; k += 1024) { for (int j = 0; j < 1024; j++) pg[j] = p[k + j]; write(o, pg, 4096); } munmap((void *)p, M[i].len);
    }
    close(o); }
  int r = (int)syscall(__NR_ioctl, fd, req, a);
  if (b && x.g == 6 && x.f == 16 && n < 512) memcpy(&M[n++], (void *)x.in, 40);
  return r; }
