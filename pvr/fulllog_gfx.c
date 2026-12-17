// fulllog_gfx.c = fulllog.c plus a dump at 130.10 RGXKickTA3D2 (render submit; input 256 bytes, output 12 =
// error, TA fence, 3D fence; TI header generated/volcanic/rgxta3d_bridge). The 130.10 dump goes to $PVRDUMP.ta3d and the log
// line is SUBMIT_DUMP_TA3D, so the later copy submit cannot overwrite it. CMD lines: the whole TA, 3D and 3DPR FW commands
// of 130.10. 137.4 and 129.8 unchanged.
// Passive LD_PRELOAD logger for our own test process (fill.c). Writes one text line per event to
// $PVRLOG, in call order: open/openat of /dev files, every ioctl (bridge calls with full input
// AND output buffers; the PVRSRV error is one u32 field of the output, its place depends on the call,
// see tools/bridgedec.py), PTR lines with 256 bytes behind each user pointer in a bridge input, mmap/munmap of
// tracked fds, close, poll/ppoll (sync fd waits), dup. At submit 137.4 it dumps every readable
// renderD/dmabuf mapping to $PVRDUMP (also at compute submit 129.8) (records: u64 addr, u64 size, data; max 4 MiB each).
// It never issues an ioctl of its own; it only forwards the caller's.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <time.h>
#include <sys/uio.h>
#include <unistd.h>
struct pvr_cmd { uint32_t group, func; uint64_t in, out; uint32_t in_size, out_size; };
static int lfd = -1, seq;
static char tracked[1024]; // 1 = /dev node we saw opened, 2 = fd seen in a sync-like ioctl
static void out(const char *s, int n) {
  if (lfd < 0) { const char *p = getenv("PVRLOG"); lfd = p ? (int)syscall(__NR_openat, AT_FDCWD, p, O_WRONLY | O_CREAT | O_TRUNC | O_APPEND | O_CLOEXEC, 0644) : 2; }
  syscall(__NR_write, lfd, s, n);
}
static int hex(char *b, int n, int cap, const void *p, uint32_t len) {
  for (uint32_t i = 0; i < len && n + 3 < cap; i++) n += snprintf(b + n, cap - n, "%02x", ((const uint8_t *)p)[i]);
  return n;
}
static uint64_t ns(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000ull + t.tv_nsec; }
static void ptrs(const struct pvr_cmd *c, char *b, int cap) { // 256 bytes behind every u64 input field that is a readable user address
  for (uint32_t i = 0; i + 8 <= c->in_size; i += 4) { uint64_t q; memcpy(&q, (uint8_t *)c->in + i, 8); uint8_t m[256];
    q &= 0x00ffffffffffffffull; // strip the heap pointer tag (top byte 0xb4 on this phone)
    if (q < 0x10000 || q >= 0x8000000000ull) continue;
    struct iovec l = {m, sizeof m}, r = {(void *)q, sizeof m}; if (process_vm_readv(getpid(), &l, 1, &r, 1, 0) != (ssize_t)sizeof m) continue;
    int n = snprintf(b, cap, "PTR %u.%u +%u 0x%lx ", c->group, c->func, i, (unsigned long)q); n = hex(b, n, cap, m, sizeof m); b[n++] = '\n'; out(b, n); }
}
static int ta3d; // set while dumping for 130.10: the dump goes to $PVRDUMP.ta3d, so a later copy submit (137.4) does not overwrite it
static void dump(void) {
  const char *p = getenv("PVRDUMP"); if (!p) return; char pn[512]; snprintf(pn, sizeof pn, "%s%s", p, ta3d ? ".ta3d" : "");
  FILE *f = fopen("/proc/self/maps", "r"); int o = open(pn, O_WRONLY | O_CREAT | O_TRUNC, 0644); char l[600]; static uint32_t pg[1024];
  while (f && fgets(l, sizeof l, f)) { uint64_t a, e; char pr[8];
    if (sscanf(l, "%lx-%lx %7s", &a, &e, pr) != 3 || pr[0] != 'r' || !(strstr(l, "renderD") || strstr(l, "dmabuf"))) continue;
    uint64_t h[2] = {a, e - a > (4u << 20) ? (4u << 20) : e - a}; write(o, h, 16);
    for (uint64_t i = 0; i < h[1]; i += 4096) { for (int k = 0; k < 1024; k++) pg[k] = ((volatile uint32_t *)(a + i))[k]; write(o, pg, 4096); } }
  if (f) fclose(f); if (o >= 0) close(o);
  if (f) { f = fopen("/proc/self/maps", "r"); char b[700]; while (fgets(l, sizeof l, f)) if (strstr(l, "renderD") || strstr(l, "dmabuf") || strstr(l, "sync")) out(b, snprintf(b, sizeof b, "MAPS %s", l)); fclose(f); }
}
// 130.10 input offsets (header order, packed): 3DCmd ptr +104, 3DPRCmd +112, TACmd +120, sizes 3D +192, 3DPR +196, TA +248.
// The PTR lines show only 256 bytes; the FW commands may be longer, so log them whole (up to 16 KiB each).
static void ta3dcmds(const struct pvr_cmd *c, char *b, int cap) {
  static const struct { const char *nm; uint32_t po, so; } k[3] = {{"TA", 120, 248}, {"3D", 104, 192}, {"3DPR", 112, 196}};
  if (c->in_size < 256) return;
  for (int i = 0; i < 3; i++) { uint64_t q; uint32_t sz; memcpy(&q, (uint8_t *)c->in + k[i].po, 8); memcpy(&sz, (uint8_t *)c->in + k[i].so, 4);
    q &= 0x00ffffffffffffffull; if (!q || !sz || sz > 16384) continue;
    int n = snprintf(b, cap, "CMD 130.10 %s size=%u ", k[i].nm, sz); n = hex(b, n, cap, (void *)q, sz); b[n++] = '\n'; out(b, n); }
}
static void note_open(const char *path, int ret) {
  if (!path || strncmp(path, "/dev/", 5)) return;
  if (ret >= 0 && ret < 1024) tracked[ret] = 1;
  char b[400]; out(b, snprintf(b, sizeof b, "%d %lu OPEN %s ret=%d errno=%d\n", seq++, (unsigned long)ns(), path, ret, ret < 0 ? errno : 0));
}
int open(const char *path, int fl, ...) { va_list ap; va_start(ap, fl); int m = va_arg(ap, int); va_end(ap);
  int r = (int)syscall(__NR_openat, AT_FDCWD, path, fl, m); int e = errno; note_open(path, r); errno = e; return r; }
int __open_2(const char *path, int fl) { return open(path, fl, 0); }
int openat(int d, const char *path, int fl, ...) { va_list ap; va_start(ap, fl); int m = va_arg(ap, int); va_end(ap);
  int r = (int)syscall(__NR_openat, d, path, fl, m); int e = errno; note_open(path, r); errno = e; return r; }
int __openat_2(int d, const char *path, int fl) { return openat(d, path, fl, 0); }
int close(int fd) {
  int r = (int)syscall(__NR_close, fd); int e = errno;
  if (fd >= 0 && fd < 1024 && tracked[fd]) { char b[80]; out(b, snprintf(b, sizeof b, "%d %lu CLOSE fd=%d ret=%d\n", seq++, (unsigned long)ns(), fd, r)); tracked[fd] = 0; }
  errno = e; return r;
}
int dup(int fd) {
  int r = (int)syscall(__NR_fcntl, fd, F_DUPFD, 0); int e = errno;
  if (fd >= 0 && fd < 1024 && tracked[fd]) { if (r >= 0 && r < 1024) tracked[r] = tracked[fd]; char b[80]; out(b, snprintf(b, sizeof b, "%d %lu DUP fd=%d ret=%d\n", seq++, (unsigned long)ns(), fd, r)); }
  errno = e; return r; }
void *mmap(void *a, size_t len, int prot, int fl, int fd, off_t off) {
  void *r = (void *)syscall(__NR_mmap, a, len, prot, fl, fd, off); int e = errno;
  if (fd >= 0 && fd < 1024 && tracked[fd]) { char b[200]; out(b, snprintf(b, sizeof b, "%d %lu MMAP fd=%d len=0x%zx prot=%d flags=0x%x off=0x%lx ret=%p\n", seq++, (unsigned long)ns(), fd, len, prot, fl, (unsigned long)off, r)); }
  errno = e; return r;
}
void *mmap64(void *a, size_t len, int prot, int fl, int fd, off64_t off) { return mmap(a, len, prot, fl, fd, off); }
int munmap(void *a, size_t len) {
  int r = (int)syscall(__NR_munmap, a, len); int e = errno;
  char b[120]; out(b, snprintf(b, sizeof b, "%d %lu MUNMAP %p len=0x%zx ret=%d\n", seq++, (unsigned long)ns(), a, len, r));
  errno = e; return r;
}
int poll(struct pollfd *f, nfds_t n, int t) {
  char b[300]; int k = snprintf(b, sizeof b, "%d %lu POLL n=%u timeout=%d fds=", seq++, (unsigned long)ns(), (unsigned)n, t);
  for (nfds_t i = 0; i < n && i < 8; i++) k += snprintf(b + k, sizeof b - k, "%d/%x ", f[i].fd, f[i].events);
  struct timespec ts = {t / 1000, (t % 1000) * 1000000}; int r = (int)syscall(__NR_ppoll, f, n, t < 0 ? 0 : &ts, 0, 8); int e = errno;
  k += snprintf(b + k, sizeof b - k, "ret=%d rev=", r); for (nfds_t i = 0; i < n && i < 8; i++) k += snprintf(b + k, sizeof b - k, "%x ", f[i].revents);
  b[k++] = '\n'; out(b, k); errno = e; return r;
}
int ioctl(int fd, int req, ...) {
  va_list ap; va_start(ap, req); void *arg = va_arg(ap, void *); va_end(ap);
  uint32_t r = (uint32_t)req; int type = (r >> 8) & 0xff, nr = r & 0xff, size = (r >> 16) & 0x3fff;
  struct pvr_cmd c; int bridge = type == 'd' && nr == 0x40 && size == sizeof c;
  static char b[1 << 17]; int n;
  if (bridge) memcpy(&c, arg, sizeof c);
  if (bridge && ((c.group == 137 && c.func == 4) || (c.group == 129 && c.func == 8))) { out("SUBMIT_DUMP\n", 12); dump(); }
  if (bridge && c.group == 130 && c.func == 10) { out("SUBMIT_DUMP_TA3D\n", 17); ta3d = 1; dump(); ta3d = 0; }
  n = snprintf(b, sizeof b, "%d %lu IOCTL fd=%d req=0x%08x", seq++, (unsigned long)ns(), fd, r);
  if (bridge) { n += snprintf(b + n, sizeof b - n, " BR %u.%u in=%u out=%u IN=", c.group, c.func, c.in_size, c.out_size); n = hex(b, n, sizeof b, (void *)c.in, c.in_size); }
  else if (size && arg && (r >> 30) & 1) { n += snprintf(b + n, sizeof b - n, " ARGW="); n = hex(b, n, sizeof b, arg, size); }
  if (bridge) { static char pb[1024]; ptrs(&c, pb, sizeof pb); }
  if (bridge && c.group == 130 && c.func == 10) { static char cb[40000]; ta3dcmds(&c, cb, sizeof cb); }
  long ret = syscall(__NR_ioctl, fd, req, arg); int e = errno;
  n += snprintf(b + n, sizeof b - n, " ret=%ld errno=%d", ret, ret < 0 ? e : 0);
  if (bridge) { n += snprintf(b + n, sizeof b - n, " OUT="); n = hex(b, n, sizeof b, (void *)c.out, c.out_size); }
  else if (size && arg && (r >> 31) & 1) { n += snprintf(b + n, sizeof b - n, " ARGR="); n = hex(b, n, sizeof b, arg, size); }
  b[n++] = '\n'; out(b, n); errno = e; return (int)ret;
}
