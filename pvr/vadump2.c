// vadump2.c = vadump_gfx.c plus the memory mapped through RESERVATIONS (TEXTURE-NOTES 11.1).
// vadump/vadump_gfx record a buffer only when 6.16 (map PMR at a VA) is called. The vendor maps the texture-state
// pages ('image_state[?:?]', flags 0x1833, i.e. CPU-readable) and every 'VK PHYSICAL ALLOCATION' (VkDeviceMemory)
// differently: 6.31 reserves a range (in +0 base, +8 size; out +0 reservation handle), 6.33 maps PMR pages into it
// (in +8 PMR, +16 reservation, +24 page count u32, +28 first PMR page u32, +32 page index in the reservation u32).
// Those never reached M[] (not even a NOREAD line). Here they are dumped too, at VA = base + index * 4096, only the
// mapped pages (the image_state reservation is 1 GiB). Readability comes from the 6.8 allocation flags (in +0; bit
// 0x10 CPU read; out +8 PMR handle), checked BEFORE mmap (touching a GPU-only PMR could SIGBUS the run).
// Output format unchanged (u64 va, size, flags, data), same files: 130.10 -> $VADUMP.ta3d, 137.4/129.8 -> $VADUMP;
// new: the first 137.4/129.8 before any 130.10 (captri's texture upload) also goes to $VADUMP.pre, so the readback
// copy cannot overwrite it. 6.34 (unmap pages) is not followed: a stale entry is dumped as it is at dump time.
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
static struct { uint64_t pmr, fl, len; } A[2048]; static int na;           // 6.8
static struct { uint64_t h, base, len; } R[256]; static int nr;            // 6.31
static struct { uint64_t pmr, resv; uint32_t cnt, poff, vidx; } P[512]; static int np; // 6.33
static int seen3d, pre;
static int alloc_of(uint64_t pmr) { for (int i = na - 1; i >= 0; i--) if (A[i].pmr == pmr) return i; return -1; }
static int resv_of(uint64_t h) { for (int i = nr - 1; i >= 0; i--) if (R[i].h == h) return i; return -1; }
static void pages(int o, int fd, uint64_t pmr, uint64_t maplen, uint64_t va, uint64_t off, uint64_t len, uint64_t fl) {
  static uint32_t pg[1024];
  volatile uint32_t *p = mmap(0, maplen, PROT_READ, MAP_SHARED, fd, pmr << 12);
  if (p == MAP_FAILED) { fprintf(stderr, "NOMAP va 0x%lx pmr 0x%lx\n", (long)va, (long)pmr); return; }
  uint64_t h[3] = {va, len, fl}; write(o, h, 24);
  for (uint64_t k = off / 4; k < (off + len) / 4; k += 1024) { for (int j = 0; j < 1024; j++) pg[j] = p[k + j]; write(o, pg, 4096); }
  munmap((void *)p, maplen);
}
static void dump(int fd, const char *suffix) {
  char vn[512]; snprintf(vn, sizeof vn, "%s%s", getenv("VADUMP"), suffix); int o = open(vn, O_WRONLY | O_CREAT | O_TRUNC, 0644);
  for (int i = 0; i < n; i++)
    if (!(M[i].fl & 0x10)) fprintf(stderr, "NOREAD va 0x%lx len 0x%lx flags 0x%lx\n", (long)M[i].va, (long)M[i].len, (long)M[i].fl);
    else pages(o, fd, M[i].pmr, M[i].len, M[i].va, 0, M[i].len, M[i].fl);
  for (int i = 0; i < np; i++) {
    int a = alloc_of(P[i].pmr), r = resv_of(P[i].resv);
    if (r < 0) { fprintf(stderr, "NORESV pmr 0x%lx resv 0x%lx\n", (long)P[i].pmr, (long)P[i].resv); continue; }
    uint64_t va = R[r].base + (uint64_t)P[i].vidx * 4096, off = (uint64_t)P[i].poff * 4096, len = (uint64_t)P[i].cnt * 4096;
    if (a < 0 || off + len > A[a].len) { fprintf(stderr, "NOALLOC va 0x%lx pmr 0x%lx\n", (long)va, (long)P[i].pmr); continue; }
    if (!(A[a].fl & 0x10)) { fprintf(stderr, "NOREAD va 0x%lx len 0x%lx flags 0x%lx (6.33)\n", (long)va, (long)len, (long)A[a].fl); continue; }
    pages(o, fd, P[i].pmr, A[a].len, va, off, len, A[a].fl | 0x8000000000000000ull); // top bit: mapped through 6.33
  }
  close(o);
}
int ioctl(int fd, int req, ...) { va_list ap; va_start(ap, req); void *a = va_arg(ap, void *); va_end(ap); struct c x = {0}; int b = (uint32_t)req == 0xc0206440u; if (b) memcpy(&x, a, sizeof x);
  if (b && ((x.g == 137 && x.f == 4) || (x.g == 129 && x.f == 8))) { if (!seen3d && !pre) { pre = 1; dump(fd, ".pre"); } dump(fd, ""); }
  if (b && x.g == 130 && x.f == 10) { seen3d = 1; dump(fd, ".ta3d"); }
  int r = (int)syscall(__NR_ioctl, fd, req, a);
  if (b && r == 0) {
    const uint8_t *i = (const uint8_t *)x.in, *ou = (const uint8_t *)x.out;
    if (x.g == 6 && x.f == 16 && n < 512) memcpy(&M[n++], i, 40);
    if (x.g == 6 && x.f == 8 && na < 2048 && x.is >= 16 && x.os >= 16) { memcpy(&A[na].fl, i, 8); memcpy(&A[na].len, i + 8, 8); memcpy(&A[na].pmr, ou + 8, 8); na++; }
    if (x.g == 6 && x.f == 31 && nr < 256 && x.is >= 16 && x.os >= 8) { memcpy(&R[nr].base, i, 8); memcpy(&R[nr].len, i + 8, 8); memcpy(&R[nr].h, ou, 8); nr++; }
    if (x.g == 6 && x.f == 33 && np < 512 && x.is >= 36) { memcpy(&P[np].pmr, i + 8, 8); memcpy(&P[np].resv, i + 16, 8); memcpy(&P[np].cnt, i + 24, 4);
      memcpy(&P[np].poff, i + 28, 4); memcpy(&P[np].vidx, i + 32, 4); np++; }
  }
  return r; }
