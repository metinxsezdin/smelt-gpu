// LD_PRELOAD logger for our own test process: records pvrsrvkm bridge calls (DRM command 0x40).
#define _GNU_SOURCE
#include <errno.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>
struct pvr_cmd { uint32_t group, func; uint64_t in, out; uint32_t in_size, out_size; }; // public pvr_drm.h layout
static void put(const char *s, int n) { syscall(__NR_write, 2, s, n); }
int ioctl(int fd, int req, ...) {
  va_list ap; va_start(ap, req); void *arg = va_arg(ap, void *); va_end(ap);
  uint32_t r = (uint32_t)req; int type = (r >> 8) & 0xff, nr = r & 0xff, size = (r >> 16) & 0x3fff;
  struct pvr_cmd c; int bridge = type == 'd' && nr == 0x40 && size == sizeof c;
  if (bridge) memcpy(&c, arg, sizeof c);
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
