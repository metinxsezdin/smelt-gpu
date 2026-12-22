// importq: under which lengths and flags the kernel maps memory that the vendor's Vulkan exported (shadow125: 6.16 said error 3).
// It exports a buffer as gpu-host does, imports it with 11.0 and maps it with 6.16 on connections of its own, and gives it all back.
// No queue is fetched, no GPU context is made, nothing is submitted: the GPU never sees any of it.
//
//   importq          every case          importq --list     the case names        importq NAME...    only these cases
//
// Each case runs in a child process of its own. One still running after CASE_S seconds is a hang: the parent kills it, says STOP and
// ends with exit code 3. Output: one fact a line, "KIND key=value ...":
//   BUFFER   what Vulkan exported: memory type, bytes asked and allocated, the descriptor's bytes
//   IMPORT   11.0: the size and alignment the kernel reports
//   MAP      6.16: length, flags, address; result=ok, pvrN (PVRSRV error N: 3 INVALID_PARAMS, 25 RETRY) or errnoN
//   EXPECT   what devicemem_server.c says of the MAP before it: as=said or as=OTHER
//   CASE     how a case ended
// Build and run: pvr/sh/run_importq.sh. FAKE (host, no phone): cc -DFAKE -o importq importq.c: the same flow against the rule itself.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

enum { CASE_S = 10, OK = 0, INVALID_PARAMS = 3 };
#define FRAME (780ull * 1740 * 4)        // 0x52d640: the frame
#define ROUNDED 0x530000ull              // what the runtime asks for: 64 KiB steps
#define PAGES 0x52e000ull                // whole pages of the frame: what shadow125 mapped
#define VA_A 0x8006000000ull             // guest_tex.rs FRAMES_VA
#define VA_B 0x8006800000ull
#define COUNT(a) (sizeof(a) / sizeof *(a))

// ---- the kernel, as smelt/smelt-kmd/src/abi.rs has it --------------------------------------------------------------------

#pragma pack(push, 1)
struct cmd { uint32_t group, func; uint64_t in, out; uint32_t in_size, out_size; };
struct version { int32_t major, minor, patch; uint32_t pad; uint64_t name_len, name, date_len, date, desc_len, desc; };
struct in_connect { uint32_t opts, build, version, flags; };
struct out_connect { uint64_t bvnc; uint32_t err, caps; uint8_t arch; };
struct in_align { uint64_t ptr; uint32_t size; };
struct in_handle { uint64_t h; };
struct out_handle { uint64_t h; uint32_t err; };
struct out_ctx { uint64_t ctx, priv; uint32_t err, line; };
struct in_details { uint64_t name; uint32_t cfg, idx, name_size; };
struct out_details { uint64_t base, len, reserved, name; uint32_t err, flags, log2_page, log2_import, vmra; };
struct in_heap { uint64_t ctx; uint32_t cfg, idx; };
struct in_import { uint64_t flags, name; int32_t fd; uint32_t name_size; };
struct out_import { uint64_t align, size, pmr; uint32_t err; };
struct in_map { uint64_t addr, flags, len, heap, pmr; };
#pragma pack(pop)
_Static_assert(sizeof(struct cmd) == 32 && sizeof(struct version) == 64 && sizeof(struct in_connect) == 16 && sizeof(struct out_connect) == 17, "abi");
_Static_assert(sizeof(struct in_align) == 12 && sizeof(struct out_ctx) == 24 && sizeof(struct in_details) == 20 && sizeof(struct out_details) == 52, "abi");
_Static_assert(sizeof(struct in_heap) == 16 && sizeof(struct in_import) == 24 && sizeof(struct out_import) == 28 && sizeof(struct in_map) == 40, "abi");

static const uint32_t ALIGN[36] = {0x1b8, 0, 8, 0x1b0, 0x1b4, 0xf30, 8, 0xdb0, 0xde8, 0x448, 8, 0x234, 0x9a0, 0x910, 0x934, 0x958, 0x97c, 0xb0,
    0x10, 0x248, 0x10, 0x78, 8, 0x48, 0, 8, 0x10, 0x18, 0x20, 0x100, 0x50, 0x58, 0x70, 0x10, 0x38, 8};

#ifdef FAKE
static uint64_t fake_size[64];  // by descriptor
static uint64_t fake_pmr[64];
static int fake_pmrs;
static int kernel_call(int fd, struct cmd *c) {
  (void)fd;
  memset((void *)(uintptr_t)c->out, 0, c->out_size);
  if (c->group == 11) {
    const struct in_import *i = (void *)(uintptr_t)c->in;
    struct out_import *o = (void *)(uintptr_t)c->out;
    fake_pmr[++fake_pmrs] = fake_size[i->fd];
    o->align = 4096, o->size = fake_size[i->fd], o->pmr = (uint64_t)fake_pmrs;
  } else if (c->group == 6 && c->func == 16) {
    const struct in_map *i = (void *)(uintptr_t)c->in;
    struct out_handle *o = (void *)(uintptr_t)c->out;
    o->h = 77, o->err = i->len == fake_pmr[i->pmr] ? OK : INVALID_PARAMS;
  } else if (c->group == 6 && c->func == 25) {
    ((struct out_details *)(uintptr_t)c->out)->base = 0x8000000000;
  } else if (c->group == 1 && c->func == 0) {
    ((struct out_connect *)(uintptr_t)c->out)->bvnc = 0x00470002099004bc;
  }
  return 0;
}
#else
static int kernel_call(int fd, struct cmd *c) { return ioctl(fd, 0xc0206440u, c); }
#endif

// 0, a PVRSRV error, or -errno. RETRY only for the destroy calls (8 bytes in, 4 out), as rawtri.
static int call(int fd, uint32_t g, uint32_t f, const void *in, uint32_t in_size, void *out, uint32_t out_size, uint32_t err_at) {
  struct cmd c = {g, f, (uintptr_t)in, (uintptr_t)out, in_size, out_size};
  uint32_t e = 0;
  for (int tries = 0; tries < 200; tries++) {
    if (kernel_call(fd, &c)) return -errno;
    memcpy(&e, (char *)out + err_at, 4);
    if (e != 25 || in_size != 8 || out_size != 4) break;
    usleep(10000);
  }
  return (int)e;
}
#define CALL(fd, g, f, in, out, err) call(fd, g, f, &(in), sizeof(in), &(out), sizeof(out), err)

static const char *said(int r) {
  static char b[4][16];
  static int i;
  if (!r) return "ok";
  i = (i + 1) % 4;
  snprintf(b[i], sizeof b[i], r > 0 ? "pvr%d" : "errno%d", r > 0 ? r : -r);
  return b[i];
}

typedef struct { int fd; uint64_t ctx, heap; } Conn;

static bool gone(const char *what, int r) { printf("STOPPED at=%s result=%s\n", what, said(r)); return false; }
static void destroy(const Conn *c, uint32_t f, uint64_t h) {
  struct in_handle i = {h};
  uint32_t o = 0;
  int r = CALL(c->fd, 6, f, i, o, 0);
  if (r) printf("DESTROY call=6.%u result=%s\n", f, said(r));
}

// Connect, one memory context and heap 1 of it.
static bool open_conn(Conn *c) {
  *c = (Conn){.fd = -1};
#ifdef FAKE
  c->fd = 0;
#else
  c->fd = open("/dev/dri/renderD128", O_RDWR | O_CLOEXEC);
  if (c->fd < 0) return gone("open", -errno);
  char name[16] = {0};
  struct version v = {.name_len = 15, .name = (uintptr_t)name};
  if (ioctl(c->fd, 0xc0406400u, &v)) return gone("version", -errno);
  if (v.major != 26 || v.minor != 1 || v.patch != 6967606) { printf("STOPPED at=version is=%d.%d.%d\n", v.major, v.minor, v.patch); return false; }
#endif
  struct in_connect ic = {0x80020010u, 6967606, 0x1a0001, 0x20};
  struct out_connect oc = {0};
  int r = CALL(c->fd, 1, 0, ic, oc, 8);
  if (r || oc.bvnc != 0x00470002099004bc) return gone("connect", r);
  struct in_align ia = {(uintptr_t)ALIGN, 36};
  uint32_t oe = 0;
  if ((r = CALL(c->fd, 1, 10, ia, oe, 0))) return gone("align", r);
  uint8_t kernel = 0;
  struct out_ctx ox = {0};
  if ((r = CALL(c->fd, 6, 9, kernel, ox, 16))) return gone("context", r);
  c->ctx = ox.ctx;
  char hn[160];
  struct in_details id = {(uintptr_t)hn, 0, 1, sizeof hn};
  struct out_details od = {0};
  if ((r = CALL(c->fd, 6, 25, id, od, 32))) return gone("heap-details", r);
  if (od.base != 0x8000000000) { printf("STOPPED at=heap base=0x%" PRIx64 "\n", od.base); return false; }
  printf("HEAP base=0x%" PRIx64 " len=0x%" PRIx64 " log2_page=%u log2_import=%u\n", od.base, od.len, od.log2_page, od.log2_import);
  struct in_heap ih = {c->ctx, 0, 1};
  struct out_handle oh = {0};
  if ((r = CALL(c->fd, 6, 11, ih, oh, 8))) return gone("heap", r);
  c->heap = oh.h;
  return true;
}
static void close_conn(const Conn *c) {
  if (c->heap) destroy(c, 12, c->heap);
  if (c->ctx) destroy(c, 10, c->ctx);
  char none = 0;
  uint32_t o = 0;
  call(c->fd, 1, 1, &none, 0, &o, sizeof o, 0);
#ifndef FAKE
  close(c->fd);
#endif
}

typedef struct { uint64_t pmr, res, size; } Mapped;

// 11.0 of `fd` and 6.16 of `len` bytes (0: what the kernel reports) at `va`; what is wrong with the length is said by the source.
static bool import(const Conn *c, int fd, uint64_t len, uint64_t flags, uint64_t va, Mapped *m) {
  static const char NAME[] = "importq";
  *m = (Mapped){0};
  struct in_import ii = {flags, (uintptr_t)NAME, fd, sizeof NAME};
  struct out_import oi = {0};
  int r = CALL(c->fd, 11, 0, ii, oi, 24);
  printf("IMPORT flags=0x%" PRIx64 " result=%s size=0x%" PRIx64 " align=0x%" PRIx64 "\n", flags, said(r), oi.size, oi.align);
  if (r) return false;
  m->pmr = oi.pmr, m->size = oi.size;
  if (!len) len = oi.size;
  struct in_map im = {va, flags, len, c->heap, oi.pmr};
  struct out_handle om = {0};
  r = CALL(c->fd, 6, 16, im, om, 8);
  int rule = len == oi.size ? OK : INVALID_PARAMS;
  printf("MAP len=0x%" PRIx64 " of=0x%" PRIx64 " flags=0x%" PRIx64 " va=0x%" PRIx64 " result=%s\n", len, oi.size, flags, va, said(r));
  printf("EXPECT %s as=%s\n", said(rule), r == rule ? "said" : "OTHER");
  if (r) return false;
  m->res = om.h;
  return true;
}
static void unmap(const Conn *c, Mapped *m) {
  if (m->res) destroy(c, 17, m->res);
  if (m->pmr) destroy(c, 7, m->pmr);
  *m = (Mapped){0};
}

// ---- Vulkan's side -------------------------------------------------------------------------------------------------------

#ifdef FAKE
typedef struct { int next; } Vk;
static bool open_vk(Vk *v) { v->next = 10; return true; }
static int export_buffer(Vk *v, uint32_t type, uint64_t len) {
  fake_size[++v->next] = (len + 4095) & ~4095ull;
  printf("BUFFER type=%u asked=0x%" PRIx64 " fd=0x%" PRIx64 "\n", type, len, fake_size[v->next]);
  return v->next;
}
static int export_ahb(uint32_t format, uint32_t *stride) { (void)format; *stride = 800; fake_size[40] = 0x550000; return 40; }
#else
#include <android/hardware_buffer.h>
#include <dlfcn.h>
#include <vulkan/vulkan.h>
typedef struct { VkDevice d; VkPhysicalDeviceMemoryProperties m; PFN_vkGetMemoryFdKHR get_fd; } Vk;

static bool open_vk(Vk *v) {
  VkApplicationInfo app = {.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO, .pApplicationName = "importq", .apiVersion = VK_API_VERSION_1_3};
  VkInstanceCreateInfo ii = {.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app};
  VkInstance inst;
  VkPhysicalDevice pd;
  uint32_t n = 1;
  VkResult r = vkCreateInstance(&ii, NULL, &inst);
  if (!r) r = vkEnumeratePhysicalDevices(inst, &n, &pd);
  if (r < 0 || !n) { printf("STOPPED at=instance result=vk%d\n", r); return false; }
  vkGetPhysicalDeviceMemoryProperties(pd, &v->m);
  float one = 1;
  const char *ext = VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME;
  VkPhysicalDeviceBufferDeviceAddressFeatures a = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_BUFFER_DEVICE_ADDRESS_FEATURES, .bufferDeviceAddress = VK_TRUE};
  VkDeviceQueueCreateInfo q = {.sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &one};
  VkDeviceCreateInfo di = {.sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &a, .queueCreateInfoCount = 1, .pQueueCreateInfos = &q,
      .enabledExtensionCount = 1, .ppEnabledExtensionNames = &ext};
  if ((r = vkCreateDevice(pd, &di, NULL, &v->d))) { printf("STOPPED at=device result=vk%d\n", r); return false; }
  v->get_fd = (PFN_vkGetMemoryFdKHR)vkGetDeviceProcAddr(v->d, "vkGetMemoryFdKHR");
  return v->get_fd != NULL;
}

// A buffer of its own dedicated allocation, exported as an opaque fd (metal2vulkan-runtime memory.rs `export`), mapped where the host
// may. Kept until the process ends. -1: not made.
static int export_buffer(Vk *v, uint32_t type, uint64_t len) {
  const VkExternalMemoryHandleTypeFlags h = VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT;
  VkExternalMemoryBufferCreateInfo xb = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_BUFFER_CREATE_INFO, .handleTypes = h};
  VkBufferCreateInfo bi = {.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .pNext = &xb, .size = len,
      .usage = VK_BUFFER_USAGE_TRANSFER_SRC_BIT | VK_BUFFER_USAGE_TRANSFER_DST_BIT | VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT |
               VK_BUFFER_USAGE_INDEX_BUFFER_BIT | VK_BUFFER_USAGE_VERTEX_BUFFER_BIT | VK_BUFFER_USAGE_INDIRECT_BUFFER_BIT |
               VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT};
  VkBuffer b;
  VkMemoryRequirements need = {0};
  VkResult r = vkCreateBuffer(v->d, &bi, NULL, &b);
  if (!r) vkGetBufferMemoryRequirements(v->d, b, &need);
  VkMemoryAllocateFlagsInfo fl = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_FLAGS_INFO, .flags = VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT};
  VkMemoryDedicatedAllocateInfo de = {.sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, .pNext = &fl, .buffer = b};
  VkExportMemoryAllocateInfo xm = {.sType = VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO, .pNext = &de, .handleTypes = h};
  VkMemoryAllocateInfo mi = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &xm, .allocationSize = need.size, .memoryTypeIndex = type};
  VkDeviceMemory m;
  if (!r && (type >= v->m.memoryTypeCount || !(need.memoryTypeBits >> type & 1))) r = VK_ERROR_FEATURE_NOT_PRESENT;
  if (!r) r = vkAllocateMemory(v->d, &mi, NULL, &m);
  if (!r) r = vkBindBufferMemory(v->d, b, m, 0);
  void *at = NULL;
  if (!r && v->m.memoryTypes[type].propertyFlags & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT) r = vkMapMemory(v->d, m, 0, VK_WHOLE_SIZE, 0, &at);
  VkMemoryGetFdInfoKHR gi = {.sType = VK_STRUCTURE_TYPE_MEMORY_GET_FD_INFO_KHR, .memory = r ? VK_NULL_HANDLE : m, .handleType = h};
  int fd = -1;
  if (!r) r = v->get_fd(v->d, &gi, &fd);
  printf("BUFFER type=%u flags=0x%x asked=0x%" PRIx64 " allocated=0x%" PRIx64 " mapped=%d fd=0x%" PRIx64 " result=%s%d\n", type,
         type < v->m.memoryTypeCount ? v->m.memoryTypes[type].propertyFlags : 0, len, (uint64_t)need.size, at != NULL,
         fd < 0 ? 0 : (uint64_t)lseek(fd, 0, SEEK_END), r ? "vk" : "ok", r);
  return r ? -1 : fd;
}

typedef struct { int version, num_fds, num_ints, data[]; } Native;
// A hardware buffer that lies in rows (memq: usage 0x333), its first descriptor. Kept until the process ends.
static int export_ahb(uint32_t format, uint32_t *stride) {
  AHardwareBuffer_Desc d = {.width = 780, .height = 1740, .layers = 1, .format = format, .usage = 0x333};
  AHardwareBuffer *b = NULL;
  int e = AHardwareBuffer_allocate(&d, &b);
  const Native *(*handle)(const AHardwareBuffer *) = (const Native *(*)(const AHardwareBuffer *))dlsym(RTLD_DEFAULT, "AHardwareBuffer_getNativeHandle");
  if (e || !b || !handle) { printf("STOPPED at=ahb result=%d\n", e); return -1; }
  AHardwareBuffer_describe(b, &d);
  *stride = d.stride;
  const Native *n = handle(b);
  if (!n || n->num_fds < 1) return -1;
  printf("BUFFER ahb format=0x%x stride=%u fd=0x%" PRIx64 "\n", format, d.stride, (uint64_t)lseek(n->data[0], 0, SEEK_END));
  return n->data[0];
}
#endif

// ---- the cases -----------------------------------------------------------------------------------------------------------

typedef struct { const char *name; uint32_t type; uint64_t buffer, len, flags; } Plain;
// len 0: the size the kernel reports. Type 1 is host-coherent (the frame's), 0 device-local alone, 2 cached.
static const Plain PLAIN[] = {
    {"short", 1, ROUNDED, PAGES, 0x3},  // shadow125
    {"whole", 1, ROUNDED, 0, 0x3},      // the correction
    {"pages", 1, PAGES, 0, 0x3},        // a buffer asked for in 4 KiB pages
    {"frame", 1, FRAME, 0, 0x3},        // and one of the frame's bytes
    {"short_303", 1, ROUNDED, PAGES, 0x303},
    {"whole_1", 1, ROUNDED, 0, 0x1},
    {"whole_103", 1, ROUNDED, 0, 0x103},
    {"whole_303", 1, ROUNDED, 0, 0x303},
    {"type0", 0, ROUNDED, 0, 0x3},
    {"type2", 2, ROUNDED, 0, 0x3},
};
typedef struct { const char *name; bool (*run)(const Plain *); const Plain *p; } Case;

static bool plain(const Plain *p) {
  Vk v;
  Conn c;
  Mapped m;
  int fd = open_vk(&v) ? export_buffer(&v, p->type, p->buffer) : -1;
  if (fd < 0 || !open_conn(&c)) return false;
  import(&c, fd, p->len, p->flags, VA_A, &m);
  unmap(&c, &m);
  close_conn(&c);
  return true;
}
// As a session keeps the pool's buffers: two at once, then another in the first one's place.
static bool keep(const Plain *p) {
  (void)p;
  Vk v;
  Conn c;
  Mapped m[2];
  int fd[3];
  if (!open_vk(&v)) return false;
  for (int i = 0; i < 3; i++)
    if ((fd[i] = export_buffer(&v, 1, ROUNDED)) < 0) return false;
  if (!open_conn(&c)) return false;
  bool a = import(&c, fd[0], 0, 3, VA_A, &m[0]), b = import(&c, fd[1], 0, 3, VA_B, &m[1]);
  unmap(&c, &m[0]);
  bool again = import(&c, fd[2], 0, 3, VA_A, &m[0]);
  printf("KEEP first=%d second=%d in_place=%d\n", a, b, again);
  unmap(&c, &m[0]);
  unmap(&c, &m[1]);
  close_conn(&c);
  return true;
}
// Whether a refused 6.16 leaves the connection, and a second one beside it, as good as new.
static bool after(const Plain *p) {
  (void)p;
  Vk v;
  Conn c, d;
  Mapped m, n;
  int fd = open_vk(&v) ? export_buffer(&v, 1, ROUNDED) : -1;
  if (fd < 0 || !open_conn(&c)) return false;
  import(&c, fd, PAGES, 3, VA_A, &m);
  bool second = open_conn(&d) && import(&d, fd, 0, 3, VA_A, &n);
  if (d.fd >= 0 && second) unmap(&d, &n);
  if (d.fd >= 0) close_conn(&d);
  unmap(&c, &m);
  bool same = import(&c, fd, 0, 3, VA_A, &m);
  printf("AFTER second_connection=%d same_connection=%d\n", second, same);
  unmap(&c, &m);
  close_conn(&c);
  return true;
}
static bool ahb(uint32_t format) {
  Conn c;
  Mapped m;
  uint32_t stride = 0;
  int fd = export_ahb(format, &stride);
  if (fd < 0 || !open_conn(&c)) return false;
  import(&c, fd, 0, 3, VA_A, &m);
  unmap(&c, &m);
  close_conn(&c);
  return true;
}
static bool ahb_bgra8(const Plain *p) { (void)p; return ahb(5); }
static bool ahb_rgba16f(const Plain *p) { (void)p; return ahb(0x16); }

static size_t cases(Case *k) {
  size_t n = 0;
  for (size_t i = 0; i < COUNT(PLAIN); i++) k[n++] = (Case){PLAIN[i].name, plain, &PLAIN[i]};
  k[n++] = (Case){"keep", keep, NULL};
  k[n++] = (Case){"after", after, NULL};
  k[n++] = (Case){"ahb_bgra8", ahb_bgra8, NULL};
  k[n++] = (Case){"ahb_rgba16f", ahb_rgba16f, NULL};
  return n;
}

// False: it hung.
static bool run(const Case *k) {
  fflush(stdout);
  pid_t pid = fork();
  if (pid < 0) { printf("CASE name=%s end=fork:%d\n", k->name, errno); return true; }
  if (!pid) {
    printf("CASE name=%s begin\n", k->name);
    bool ok = k->run(k->p);
    fflush(stdout);
    _exit(ok ? 0 : 1);
  }
  int st = 0;
  for (int t = 0; t < CASE_S * 100; t++) {
    pid_t r = waitpid(pid, &st, WNOHANG);
    if (r == pid) {
      printf("CASE name=%s end=%s:%d\n", k->name, WIFSIGNALED(st) ? "signal" : "exit", WIFSIGNALED(st) ? WTERMSIG(st) : WEXITSTATUS(st));
      return true;
    }
    usleep(10000);
  }
  kill(pid, SIGKILL);
  printf("CASE name=%s end=hung\nSTOP: a case did not end\n", k->name);
  return false;
}

int main(int n, char **a) {
  setvbuf(stdout, NULL, _IOLBF, 0);
  Case k[32];
  size_t have = cases(k);
  if (n == 2 && !strcmp(a[1], "--list")) {
    for (size_t i = 0; i < have; i++) puts(k[i].name);
    return 0;
  }
  for (int i = 1; i < n; i++) {
    bool known = false;
    for (size_t j = 0; j < have; j++) known |= !strcmp(a[i], k[j].name);
    if (!known) { fprintf(stderr, "no case %s (importq --list)\n", a[i]); return 2; }
  }
  printf("IMPORTQ version=1 cases=%zu\n", n > 1 ? (size_t)n - 1 : have);
  for (size_t j = 0; j < have; j++) {
    bool want = n < 2;
    for (int i = 1; i < n; i++) want |= !strcmp(a[i], k[j].name);
    if (want && !run(&k[j])) return 3;
  }
  puts("END");
  return 0;
}
