// memq: asks the phone's Vulkan which images and buffers it can hold in memory another driver can use (EXTERNAL-MEMORY.md).
// Capability questions and plain allocations only: no queue is ever fetched, no command buffer is made, nothing is submitted.
//
//   memq            every case          memq --list     the case names        memq NAME...    only these cases
//
// Each case runs in a child process of its own (the parent never touches Vulkan), so an abort in the driver costs one case.
// A case still running after CASE_S seconds is a hang: the parent kills it, says STOP and ends with exit code 3.
// Output: one fact a line, "KIND key=value ...", no value holds a space. result=ok, or the VkResult / errno of the call that failed.
//   EXT, PROP, MEMTYPE        what the device lists
//   SEM, FENCE, BUF           external handle support (export, import, dedicated-only)
//   FMT, MOD                  format features by tiling / DRM modifier; lacks= what optimal has and this tiling has not
//   IMG                       vkGetPhysicalDeviceImageFormatProperties2 for one tiling, handle type and set of usages
//   RUNTIME                   what metal2vulkan's own rules make of those answers (sources named at runtime_lines)
//   ALLOC, FD, MMAP, REIMPORT, HOST, AHB, AHBVK, AHBIMG      the allocation checks
//   CASE                      how a case ended
// Build: aarch64-linux-android33-clang -O2 -Wall -Wextra -Werror -o memq memq.c -lvulkan -lnativewindow   (pvr/sh/run_query.sh)
#define _GNU_SOURCE
#define VK_USE_PLATFORM_ANDROID_KHR
#include <android/hardware_buffer.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <linux/dma-buf.h>
#include <signal.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <vulkan/vulkan.h>

enum { W = 780, H = 1740, CASE_S = 10 };
#define BUF_BYTES (W * H * 4ull)  // 5.4 MB: one frame
#define COUNT(a) (sizeof(a) / sizeof *(a))
#define PAGE_UP(n) (((n) + 4095) & ~4095ull)

typedef VkFormatFeatureFlags2 F2;
#define F(x) VK_FORMAT_FEATURE_2_##x

// ---- the questions -------------------------------------------------------------------------------------------------

typedef struct {
  const char *name;
  VkFormat vk, view[2];  // view: the format list of a mutable image
  uint32_t bpp, ahb;     // ahb: AHardwareBuffer format, 0 = none exists. 5 is HAL_PIXEL_FORMAT_BGRA_8888, not in the NDK
} Fmt;
static const Fmt FMTS[] = {
    {"bgra8", VK_FORMAT_B8G8R8A8_UNORM, {VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_B8G8R8A8_SRGB}, 4, 5},
    {"rgba8", VK_FORMAT_R8G8B8A8_UNORM, {VK_FORMAT_R8G8B8A8_UNORM, VK_FORMAT_R8G8B8A8_SRGB}, 4, AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM},
    {"bgra8srgb", VK_FORMAT_B8G8R8A8_SRGB, {VK_FORMAT_B8G8R8A8_SRGB, VK_FORMAT_B8G8R8A8_UNORM}, 4, 0},
    {"rgba16f", VK_FORMAT_R16G16B16A16_SFLOAT, {VK_FORMAT_R16G16B16A16_SFLOAT, VK_FORMAT_R16G16B16A16_UINT}, 8, AHARDWAREBUFFER_FORMAT_R16G16B16A16_FLOAT},
    {"r32f", VK_FORMAT_R32_SFLOAT, {VK_FORMAT_R32_SFLOAT, VK_FORMAT_R32_UINT}, 4, 0},
};

#define U(x) VK_IMAGE_USAGE_##x##_BIT
#define COPIES (U(TRANSFER_SRC) | U(TRANSFER_DST))
#define PLAIN (U(COLOR_ATTACHMENT) | U(SAMPLED) | COPIES)  // an iOS render target that is sampled later
#define LOOP VK_IMAGE_USAGE_ATTACHMENT_FEEDBACK_LOOP_BIT_EXT
typedef struct { const char *name; VkImageUsageFlags usage; VkImageCreateFlags flags; } Use;
static const Use USES[] = {
    {"copy", COPIES, 0},
    {"color", U(COLOR_ATTACHMENT), 0},
    {"sampled", U(SAMPLED), 0},
    {"plain", PLAIN, 0},
    {"plain+input", PLAIN | U(INPUT_ATTACHMENT), 0},
    {"plain+storage", PLAIN | U(STORAGE), 0},
    {"plain+loop", PLAIN | LOOP, 0},
    {"plain+mutable", PLAIN, VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT},
    {"all", PLAIN | U(INPUT_ATTACHMENT) | U(STORAGE), VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT},
    {"all+extended", PLAIN | U(INPUT_ATTACHMENT) | U(STORAGE), VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT | VK_IMAGE_CREATE_EXTENDED_USAGE_BIT},
};

enum { E_FD, E_DMABUF, E_HOST, E_AHB, E_DRM, E_FOREIGN, E_SEMFD, E_FENCEFD, E_LOOP, E_COUNT };
static const char *const WANT[E_COUNT] = {
    VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME, VK_EXT_EXTERNAL_MEMORY_DMA_BUF_EXTENSION_NAME, VK_EXT_EXTERNAL_MEMORY_HOST_EXTENSION_NAME,
    VK_ANDROID_EXTERNAL_MEMORY_ANDROID_HARDWARE_BUFFER_EXTENSION_NAME, VK_EXT_IMAGE_DRM_FORMAT_MODIFIER_EXTENSION_NAME,
    VK_EXT_QUEUE_FAMILY_FOREIGN_EXTENSION_NAME, VK_KHR_EXTERNAL_SEMAPHORE_FD_EXTENSION_NAME, VK_KHR_EXTERNAL_FENCE_FD_EXTENSION_NAME,
    VK_EXT_ATTACHMENT_FEEDBACK_LOOP_LAYOUT_EXTENSION_NAME};

typedef struct { const char *name; VkExternalMemoryHandleTypeFlagBits bit; int ext[2]; } Handle;  // ext: needed extensions, -1 = none
enum { H_NONE, H_DMABUF, H_OPAQUE, H_AHB, H_HOST };
static const Handle HANDLES[] = {
    {"none", 0, {-1, -1}},
    {"dma_buf", VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT, {E_FD, E_DMABUF}},
    {"opaque_fd", VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT, {E_FD, -1}},
    {"ahb", VK_EXTERNAL_MEMORY_HANDLE_TYPE_ANDROID_HARDWARE_BUFFER_BIT_ANDROID, {E_AHB, -1}},
    {"host", VK_EXTERNAL_MEMORY_HANDLE_TYPE_HOST_ALLOCATION_BIT_EXT, {E_HOST, -1}},
};

// ---- the device ----------------------------------------------------------------------------------------------------

typedef struct {
  VkInstance inst;
  VkPhysicalDevice pd;
  VkPhysicalDeviceProperties p;
  VkPhysicalDeviceMemoryProperties m;
  bool ext[E_COUNT];
  VkDevice d;
  PFN_vkGetMemoryFdKHR get_fd;
  PFN_vkGetMemoryFdPropertiesKHR fd_props;
  PFN_vkGetMemoryHostPointerPropertiesEXT host_props;
  PFN_vkGetImageDrmFormatModifierPropertiesEXT modifier;
  PFN_vkGetAndroidHardwareBufferPropertiesANDROID ahb_props;
} Ctx;

static const char *res(int r) {
  static char b[4][24];
  static int i;
  if (r == VK_SUCCESS) return "ok";
  switch (r) {
    case VK_ERROR_OUT_OF_HOST_MEMORY: return "out_of_host_memory";
    case VK_ERROR_OUT_OF_DEVICE_MEMORY: return "out_of_device_memory";
    case VK_ERROR_INITIALIZATION_FAILED: return "initialization_failed";
    case VK_ERROR_DEVICE_LOST: return "device_lost";
    case VK_ERROR_EXTENSION_NOT_PRESENT: return "extension_not_present";
    case VK_ERROR_FORMAT_NOT_SUPPORTED: return "format_not_supported";
    case VK_ERROR_TOO_MANY_OBJECTS: return "too_many_objects";
    case VK_ERROR_INVALID_EXTERNAL_HANDLE: return "invalid_external_handle";
    case VK_ERROR_INVALID_DRM_FORMAT_MODIFIER_PLANE_LAYOUT_EXT: return "invalid_modifier_plane_layout";
  }
  i = (i + 1) % 4;
  snprintf(b[i], sizeof b[i], "vk%d", r);
  return b[i];
}

static bool has(const Ctx *c, const Handle *h) {
  return (h->ext[0] < 0 || c->ext[h->ext[0]]) && (h->ext[1] < 0 || c->ext[h->ext[1]]);
}

static VkExtensionProperties *extensions(const Ctx *c, uint32_t *n) {
  *n = 0;
  if (vkEnumerateDeviceExtensionProperties(c->pd, NULL, n, NULL)) return NULL;
  VkExtensionProperties *e = calloc(*n + 1, sizeof *e);
  if (e && vkEnumerateDeviceExtensionProperties(c->pd, NULL, n, e) < 0) *n = 0;
  return e;
}

static bool open_physical(Ctx *c) {
  memset(c, 0, sizeof *c);
  VkApplicationInfo app = {.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO, .pApplicationName = "memq", .apiVersion = VK_API_VERSION_1_3};
  VkInstanceCreateInfo ici = {.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app};
  VkResult r = vkCreateInstance(&ici, NULL, &c->inst);
  uint32_t n = 1;
  if (!r) r = vkEnumeratePhysicalDevices(c->inst, &n, &c->pd);
  if (r < 0 || !n) { printf("OPEN call=instance result=%s devices=%u\n", res(r), n); return false; }
  vkGetPhysicalDeviceProperties(c->pd, &c->p);
  vkGetPhysicalDeviceMemoryProperties(c->pd, &c->m);
  VkExtensionProperties *e = extensions(c, &n);
  for (uint32_t i = 0; e && i < n; i++)
    for (int k = 0; k < E_COUNT; k++) c->ext[k] |= !strcmp(e[i].extensionName, WANT[k]);
  free(e);
  return true;
}

// A device with every wanted extension it lists. One queue is asked for because vkCreateDevice needs one; it is never fetched.
static bool open_device(Ctx *c) {
  if (!open_physical(c)) return false;
  const char *on[E_COUNT];
  uint32_t n = 0;
  for (int k = 0; k < E_COUNT; k++)
    if (c->ext[k] && k != E_LOOP) on[n++] = WANT[k];
  float one = 1;
  VkDeviceQueueCreateInfo q = {.sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &one};
  VkDeviceCreateInfo dci = {.sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &q,
                            .enabledExtensionCount = n, .ppEnabledExtensionNames = on};
  VkResult r = vkCreateDevice(c->pd, &dci, NULL, &c->d);
  if (r) { printf("OPEN call=vkCreateDevice result=%s extensions=%u\n", res(r), n); return false; }
#define LOAD(f, name) c->f = (PFN_##name)vkGetDeviceProcAddr(c->d, #name)
  LOAD(get_fd, vkGetMemoryFdKHR);
  LOAD(fd_props, vkGetMemoryFdPropertiesKHR);
  LOAD(host_props, vkGetMemoryHostPointerPropertiesEXT);
  LOAD(modifier, vkGetImageDrmFormatModifierPropertiesEXT);
  LOAD(ahb_props, vkGetAndroidHardwareBufferPropertiesANDROID);
  return true;
}

// ---- features ------------------------------------------------------------------------------------------------------

static const char *feat(F2 f) {
  static const struct { F2 bit; const char *n; } N[] = {
      {F(SAMPLED_IMAGE_BIT), "sampled"}, {F(SAMPLED_IMAGE_FILTER_LINEAR_BIT), "filter_linear"}, {F(STORAGE_IMAGE_BIT), "storage"},
      {F(STORAGE_IMAGE_ATOMIC_BIT), "atomic"}, {F(STORAGE_READ_WITHOUT_FORMAT_BIT), "read_no_format"},
      {F(STORAGE_WRITE_WITHOUT_FORMAT_BIT), "write_no_format"}, {F(COLOR_ATTACHMENT_BIT), "color"}, {F(COLOR_ATTACHMENT_BLEND_BIT), "blend"},
      {F(BLIT_SRC_BIT), "blit_src"}, {F(BLIT_DST_BIT), "blit_dst"}, {F(TRANSFER_SRC_BIT), "copy_src"}, {F(TRANSFER_DST_BIT), "copy_dst"}};
  static char b[4][256];
  static int i;
  i = (i + 1) % 4;
  char *s = b[i], *e = s + sizeof b[i];
  *s = 0;
  for (size_t k = 0; k < COUNT(N); k++) {
    if (f & N[k].bit) s += snprintf(s, (size_t)(e - s), "%s%s", s == b[i] ? "" : "+", N[k].n);
    f &= ~N[k].bit;
  }
  if (f) snprintf(s, (size_t)(e - s), "%s0x%" PRIx64, s == b[i] ? "" : "+", (uint64_t)f);
  return b[i][0] ? b[i] : "nothing";
}

typedef struct { uint64_t mod; uint32_t planes; F2 f; } Mod;
typedef struct { F2 linear, optimal, buffer; Mod mod[64]; uint32_t mods; } Feats;

static void features(const Ctx *c, VkFormat f, Feats *o) {
  memset(o, 0, sizeof *o);
  bool v13 = c->p.apiVersion >= VK_API_VERSION_1_3;
  VkFormatProperties3 p3 = {.sType = VK_STRUCTURE_TYPE_FORMAT_PROPERTIES_3};
  VkFormatProperties2 p = {.sType = VK_STRUCTURE_TYPE_FORMAT_PROPERTIES_2, .pNext = v13 ? &p3 : NULL};
  vkGetPhysicalDeviceFormatProperties2(c->pd, f, &p);
  o->linear = v13 ? p3.linearTilingFeatures : p.formatProperties.linearTilingFeatures;
  o->optimal = v13 ? p3.optimalTilingFeatures : p.formatProperties.optimalTilingFeatures;
  o->buffer = v13 ? p3.bufferFeatures : p.formatProperties.bufferFeatures;
  if (!c->ext[E_DRM]) return;
  VkDrmFormatModifierProperties2EXT e2[COUNT(o->mod)];
  VkDrmFormatModifierPropertiesEXT e1[COUNT(o->mod)];
  VkDrmFormatModifierPropertiesList2EXT l2 = {.sType = VK_STRUCTURE_TYPE_DRM_FORMAT_MODIFIER_PROPERTIES_LIST_2_EXT};
  VkDrmFormatModifierPropertiesListEXT l1 = {.sType = VK_STRUCTURE_TYPE_DRM_FORMAT_MODIFIER_PROPERTIES_LIST_EXT};
  p.pNext = v13 ? (void *)&l2 : (void *)&l1;
  vkGetPhysicalDeviceFormatProperties2(c->pd, f, &p);  // the count
  uint32_t n = v13 ? l2.drmFormatModifierCount : l1.drmFormatModifierCount;
  if (n > COUNT(o->mod)) { printf("NOTE modifiers=%u read=%zu\n", n, COUNT(o->mod)); n = COUNT(o->mod); }
  l2.drmFormatModifierCount = l1.drmFormatModifierCount = n;
  l2.pDrmFormatModifierProperties = e2;
  l1.pDrmFormatModifierProperties = e1;
  if (n) vkGetPhysicalDeviceFormatProperties2(c->pd, f, &p);
  o->mods = n;
  for (uint32_t i = 0; i < n; i++)
    o->mod[i] = v13 ? (Mod){e2[i].drmFormatModifier, e2[i].drmFormatModifierPlaneCount, e2[i].drmFormatModifierTilingFeatures}
                    : (Mod){e1[i].drmFormatModifier, e1[i].drmFormatModifierPlaneCount, e1[i].drmFormatModifierTilingFeatures};
}

// metal2vulkan-runtime texture.rs kept_features: what a linear image must keep of its optimal image's features.
static F2 kept(VkFormat f, VkImageUsageFlags u) {
  F2 k = F(TRANSFER_SRC_BIT) | F(TRANSFER_DST_BIT);
  if (u & U(SAMPLED)) k |= F(SAMPLED_IMAGE_BIT) | F(SAMPLED_IMAGE_FILTER_LINEAR_BIT);
  if (u & U(STORAGE)) k |= F(STORAGE_IMAGE_BIT) | F(STORAGE_READ_WITHOUT_FORMAT_BIT) | F(STORAGE_WRITE_WITHOUT_FORMAT_BIT);
  if (u & U(STORAGE) && (f == VK_FORMAT_R32_UINT || f == VK_FORMAT_R32_SINT)) k |= F(STORAGE_IMAGE_ATOMIC_BIT);
  if (u & U(COLOR_ATTACHMENT)) k |= F(COLOR_ATTACHMENT_BIT) | F(COLOR_ATTACHMENT_BLEND_BIT);
  return k;
}

// ---- image queries -------------------------------------------------------------------------------------------------

typedef struct { VkImageFormatProperties p; VkExternalMemoryProperties x; uint64_t ahb_usage; } Ans;

static VkResult ask(const Ctx *c, const Fmt *f, VkImageTiling t, uint64_t mod, const Handle *h, VkImageUsageFlags u, VkImageCreateFlags fl, Ans *a) {
  memset(a, 0, sizeof *a);
  VkPhysicalDeviceImageFormatInfo2 i = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2, .format = f->vk,
                                        .type = VK_IMAGE_TYPE_2D, .tiling = t, .usage = u, .flags = fl};
  VkImageFormatListCreateInfo list = {.sType = VK_STRUCTURE_TYPE_IMAGE_FORMAT_LIST_CREATE_INFO, .viewFormatCount = 2, .pViewFormats = f->view};
  VkPhysicalDeviceImageDrmFormatModifierInfoEXT dm = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_DRM_FORMAT_MODIFIER_INFO_EXT,
                                                      .drmFormatModifier = mod, .sharingMode = VK_SHARING_MODE_EXCLUSIVE};
  VkPhysicalDeviceExternalImageFormatInfo x = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO, .handleType = h->bit};
  if (fl & VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT) { list.pNext = i.pNext; i.pNext = &list; }
  if (t == VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT) { dm.pNext = i.pNext; i.pNext = &dm; }
  if (h->bit) { x.pNext = i.pNext; i.pNext = &x; }
  VkAndroidHardwareBufferUsageANDROID au = {.sType = VK_STRUCTURE_TYPE_ANDROID_HARDWARE_BUFFER_USAGE_ANDROID};
  VkExternalImageFormatProperties xo = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_IMAGE_FORMAT_PROPERTIES, .pNext = h == &HANDLES[H_AHB] ? &au : NULL};
  VkImageFormatProperties2 o = {.sType = VK_STRUCTURE_TYPE_IMAGE_FORMAT_PROPERTIES_2, .pNext = h->bit ? &xo : NULL};
  VkResult r = vkGetPhysicalDeviceImageFormatProperties2(c->pd, &i, &o);
  a->p = o.imageFormatProperties;
  a->x = xo.externalMemoryProperties;
  a->ahb_usage = au.androidHardwareBufferUsage;
  return r;
}

static bool can(const Ans *a, VkExternalMemoryFeatureFlags b) { return (a->x.externalMemoryFeatures & b) == b; }
#define X_EXPORT VK_EXTERNAL_MEMORY_FEATURE_EXPORTABLE_BIT
#define X_IMPORT VK_EXTERNAL_MEMORY_FEATURE_IMPORTABLE_BIT
#define X_DEDICATED VK_EXTERNAL_MEMORY_FEATURE_DEDICATED_ONLY_BIT

static void img_line(const Ctx *c, const Fmt *f, const char *tiling, VkImageTiling t, uint64_t mod, const Handle *h, const Use *u) {
  if (u->usage & LOOP && !c->ext[E_LOOP]) return;  // the bit is unknown to the driver
  if (!has(c, h)) return;                          // said once by the EXT lines
  Ans a;
  VkResult r = ask(c, f, t, mod, h, u->usage, u->flags, &a);
  printf("IMG f=%s tiling=%s handle=%s use=%s result=%s", f->name, tiling, h->name, u->name, res(r));
  if (!r) {
    printf(" max=%ux%u fits=%d", a.p.maxExtent.width, a.p.maxExtent.height, a.p.maxExtent.width >= W && a.p.maxExtent.height >= H);
    if (h->bit) printf(" export=%d import=%d dedicated_only=%d compatible=0x%x", can(&a, X_EXPORT), can(&a, X_IMPORT), can(&a, X_DEDICATED), a.x.compatibleHandleTypes);
    if (h == &HANDLES[H_AHB]) printf(" ahb_usage=0x%" PRIx64, a.ahb_usage);
  }
  printf("\n");
}

// metal2vulkan-runtime floor.rs BUFFER_USAGE: every buffer of the runtime.
#define B(x) VK_BUFFER_USAGE_##x##_BIT
#define RUNTIME_BUFFER (B(TRANSFER_SRC) | B(TRANSFER_DST) | B(UNIFORM_TEXEL_BUFFER) | B(STORAGE_TEXEL_BUFFER) | B(UNIFORM_BUFFER) | \
                        B(STORAGE_BUFFER) | B(INDEX_BUFFER) | B(VERTEX_BUFFER) | B(INDIRECT_BUFFER) | B(SHADER_DEVICE_ADDRESS))

static bool buffers_export(const Ctx *c, const Handle *h, VkBufferUsageFlags u) {
  VkPhysicalDeviceExternalBufferInfo i = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_BUFFER_INFO, .usage = u, .handleType = h->bit};
  VkExternalBufferProperties o = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_BUFFER_PROPERTIES};
  vkGetPhysicalDeviceExternalBufferProperties(c->pd, &i, &o);
  return o.externalMemoryProperties.externalMemoryFeatures & X_EXPORT;
}

// The same decisions metal2vulkan-runtime takes, so that the answer is about iDroid and not only about the driver:
//   way=surface  surface.rs Query::plane, held_usage, tiling_verdict: new_exported_surface, in place or the copy form
//                (export.rs Exports::offers asks the runtime's buffers for the handle first: buffers_ok)
//   way=modifier surface.rs modifier_image: the same call given SurfaceSpec::modifiers; a dedicated-only answer is no bar there
//   way=over     texture.rs check_over, linear_keeps, laid_extent: a texture over imported pages, in place or a copy
static void runtime_line(const Ctx *c, const Fmt *f, const Feats *ft, const char *way, const Handle *h, VkImageTiling t, uint64_t mod, const Use *u) {
  bool over = !strcmp(way, "over"), drm = t == VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT;
  const Mod *m = NULL;
  for (uint32_t i = 0; drm && i < ft->mods; i++)
    if (ft->mod[i].mod == mod && (mod || ft->mod[i].planes == 1)) m = &ft->mod[i];
  F2 own = drm ? (m ? m->f : 0) : ft->linear;
  printf("RUNTIME way=%s f=%s handle=%s tiling=", way, f->name, h->name);
  if (drm && mod) printf("drm:0x%" PRIx64, mod);
  else printf("%s", drm ? "drm_linear" : "linear");
  printf(" use=%s", u->name);
  if (!has(c, h) || (drm && !m)) { printf(" in_place=0 why=%s\n", has(c, h) ? "no_linear_modifier" : "no_extension"); return; }
  F2 lacks = ft->optimal & kept(f->vk, u->usage) & ~own;
  if (u->usage & U(COLOR_ATTACHMENT)) lacks |= F(COLOR_ATTACHMENT_BIT) & ~own;
  Ans a;
  VkResult r = ask(c, f, t, mod, h, u->usage, u->flags, &a);
  bool dedicated_ok = drm && strcmp(way, "surface");  // that image always has an allocation or an import of its own
  bool ext = !r && can(&a, over ? X_IMPORT : X_EXPORT | X_IMPORT) && (dedicated_ok || !can(&a, X_DEDICATED)) &&
             a.p.maxExtent.width >= W && a.p.maxExtent.height >= H;
  bool foreign = h != &HANDLES[H_DMABUF] || c->ext[E_FOREIGN];
  bool buffers = over || buffers_export(c, h, RUNTIME_BUFFER);
  bool unified = h != &HANDLES[H_HOST] || c->p.deviceType == VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU;
  printf(" in_place=%d feature_lacks=%s query=%s export=%d import=%d dedicated_only=%d foreign_ok=%d unified_ok=%d buffers_ok=%d\n",
         !lacks && ext && foreign && unified && buffers, feat(lacks), res(r), can(&a, X_EXPORT), can(&a, X_IMPORT), can(&a, X_DEDICATED), foreign, unified, buffers);
}

static void case_images(int fi) {
  Ctx c;
  if (!open_physical(&c)) return;
  const Fmt *f = &FMTS[fi];
  static Feats ft;
  features(&c, f->vk, &ft);
  printf("FMT f=%s tiling=optimal features=0x%" PRIx64 " has=%s\n", f->name, (uint64_t)ft.optimal, feat(ft.optimal));
  printf("FMT f=%s tiling=linear features=0x%" PRIx64 " lacks=%s\n", f->name, (uint64_t)ft.linear, feat(ft.optimal & ~ft.linear));
  printf("FMT f=%s tiling=buffer features=0x%" PRIx64 "\n", f->name, (uint64_t)ft.buffer);
  if (c.ext[E_DRM] && !ft.mods) printf("MOD f=%s count=0\n", f->name);
  for (uint32_t i = 0; i < ft.mods; i++)
    printf("MOD f=%s modifier=0x%" PRIx64 " vendor=0x%x planes=%u features=0x%" PRIx64 " lacks=%s\n", f->name, ft.mod[i].mod,
           (unsigned)(ft.mod[i].mod >> 56), ft.mod[i].planes, (uint64_t)ft.mod[i].f, feat(ft.optimal & ~ft.mod[i].f));
  static const int FDS[] = {H_NONE, H_DMABUF, H_OPAQUE, H_HOST};
  for (size_t k = 0; k < COUNT(USES); k++) {
    for (size_t h = 0; h < COUNT(FDS); h++) img_line(&c, f, "linear", VK_IMAGE_TILING_LINEAR, 0, &HANDLES[FDS[h]], &USES[k]);
    for (int h = H_NONE; h <= H_AHB; h++) img_line(&c, f, "optimal", VK_IMAGE_TILING_OPTIMAL, 0, &HANDLES[h], &USES[k]);
    for (uint32_t i = 0; i < ft.mods; i++) {
      char t[40];
      snprintf(t, sizeof t, "drm:0x%" PRIx64, ft.mod[i].mod);
      img_line(&c, f, t, VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT, ft.mod[i].mod, &HANDLES[H_DMABUF], &USES[k]);
    }
  }
  const VkImageTiling drm = VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT, lin = VK_IMAGE_TILING_LINEAR;
  for (size_t k = 0; k < COUNT(USES); k++) {
    if (strcmp(USES[k].name, "plain") && strcmp(USES[k].name, "plain+storage") && strcmp(USES[k].name, "color")) continue;
    runtime_line(&c, f, &ft, "surface", &HANDLES[H_DMABUF], drm, 0, &USES[k]);
    runtime_line(&c, f, &ft, "surface", &HANDLES[H_OPAQUE], lin, 0, &USES[k]);
    for (uint32_t i = 0; i < ft.mods; i++) runtime_line(&c, f, &ft, "modifier", &HANDLES[H_DMABUF], drm, ft.mod[i].mod, &USES[k]);
    runtime_line(&c, f, &ft, "over", &HANDLES[H_DMABUF], lin, 0, &USES[k]);
    runtime_line(&c, f, &ft, "over", &HANDLES[H_DMABUF], drm, 0, &USES[k]);
    runtime_line(&c, f, &ft, "over", &HANDLES[H_HOST], lin, 0, &USES[k]);
  }
}

// ---- the device's lists --------------------------------------------------------------------------------------------

static void nospace(char *s) { for (; *s; s++) if (*s == ' ') *s = '_'; }

static void case_caps(int unused) {
  (void)unused;
  Ctx c;
  if (!open_physical(&c)) return;
  uint32_t v = c.p.apiVersion, n;
  VkPhysicalDeviceExternalMemoryHostPropertiesEXT hp = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_MEMORY_HOST_PROPERTIES_EXT};
  VkPhysicalDeviceMaintenance4Properties m4 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_4_PROPERTIES, .pNext = c.ext[E_HOST] ? &hp : NULL};
  VkPhysicalDeviceMaintenance3Properties m3 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_3_PROPERTIES,
                                               .pNext = v >= VK_API_VERSION_1_3 ? (void *)&m4 : m4.pNext};
  VkPhysicalDeviceDriverProperties dp = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DRIVER_PROPERTIES, .pNext = &m3};
  VkPhysicalDeviceProperties2 p2 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2, .pNext = v >= VK_API_VERSION_1_2 ? (void *)&dp : (void *)&m3};
  vkGetPhysicalDeviceProperties2(c.pd, &p2);
  nospace(c.p.deviceName), nospace(dp.driverName), nospace(dp.driverInfo);
  printf("PROP device=%s api=%u.%u.%u driver_version=0x%x type=%d driver=%s info=%s\n", c.p.deviceName, VK_API_VERSION_MAJOR(v),
         VK_API_VERSION_MINOR(v), VK_API_VERSION_PATCH(v), c.p.driverVersion, c.p.deviceType, dp.driverName, dp.driverInfo);
  const VkPhysicalDeviceLimits *l = &c.p.limits;
  printf("PROP max_image_2d=%u max_allocations=%u max_allocation=0x%" PRIx64 " max_buffer=0x%" PRIx64 "\n", l->maxImageDimension2D,
         l->maxMemoryAllocationCount, m3.maxMemoryAllocationSize, m4.maxBufferSize);
  printf("PROP buffer_image_granularity=0x%" PRIx64 " copy_row_pitch_align=0x%" PRIx64 " copy_offset_align=0x%" PRIx64 " non_coherent_atom=0x%" PRIx64
         " min_map_align=0x%zx\n", l->bufferImageGranularity, l->optimalBufferCopyRowPitchAlignment, l->optimalBufferCopyOffsetAlignment,
         l->nonCoherentAtomSize, l->minMemoryMapAlignment);
  printf("PROP min_imported_host_pointer_align=0x%" PRIx64 " cpu_page=0x%x\n", hp.minImportedHostPointerAlignment, getpagesize());
  for (int k = 0; k < E_COUNT; k++) printf("EXT wanted=%s present=%d\n", WANT[k], c.ext[k]);
  VkExtensionProperties *e = extensions(&c, &n);
  for (uint32_t i = 0; e && i < n; i++) printf("EXT name=%s rev=%u\n", e[i].extensionName, e[i].specVersion);
  free(e);
  for (uint32_t i = 0; i < c.m.memoryTypeCount; i++) {
    VkMemoryPropertyFlags f = c.m.memoryTypes[i].propertyFlags;
    printf("MEMTYPE i=%u heap=%u heap_mib=%" PRIu64 " flags=0x%x device_local=%d visible=%d coherent=%d cached=%d lazy=%d protected=%d\n", i,
           c.m.memoryTypes[i].heapIndex, c.m.memoryHeaps[c.m.memoryTypes[i].heapIndex].size >> 20, f, !!(f & VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT),
           !!(f & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT), !!(f & VK_MEMORY_PROPERTY_HOST_COHERENT_BIT), !!(f & VK_MEMORY_PROPERTY_HOST_CACHED_BIT),
           !!(f & VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT), !!(f & VK_MEMORY_PROPERTY_PROTECTED_BIT));
  }
  static const struct { const char *n; VkBufferUsageFlags u; } BU[] = {{"copy", B(TRANSFER_SRC) | B(TRANSFER_DST)}, {"runtime", RUNTIME_BUFFER}};
  for (size_t h = H_DMABUF; h < COUNT(HANDLES); h++)
    for (size_t k = 0; k < COUNT(BU); k++) {
      if (!has(&c, &HANDLES[h])) { printf("BUF handle=%s use=%s result=no_extension\n", HANDLES[h].name, BU[k].n); continue; }
      VkPhysicalDeviceExternalBufferInfo i = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_BUFFER_INFO, .usage = BU[k].u, .handleType = HANDLES[h].bit};
      VkExternalBufferProperties o = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_BUFFER_PROPERTIES};
      vkGetPhysicalDeviceExternalBufferProperties(c.pd, &i, &o);
      Ans a = {.x = o.externalMemoryProperties};
      printf("BUF handle=%s use=%s result=ok export=%d import=%d dedicated_only=%d compatible=0x%x\n", HANDLES[h].name, BU[k].n, can(&a, X_EXPORT),
             can(&a, X_IMPORT), can(&a, X_DEDICATED), a.x.compatibleHandleTypes);
    }
  static const struct { const char *n; uint32_t bit; } SH[] = {{"opaque_fd", 1}, {"sync_fd", 0x10}}, FH[] = {{"opaque_fd", 1}, {"sync_fd", 8}};
  _Static_assert(VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_SYNC_FD_BIT == 0x10 && VK_EXTERNAL_FENCE_HANDLE_TYPE_SYNC_FD_BIT == 8, "handle bits");
  for (int k = 0; k < 2; k++) {
    for (int t = 0; t < 2; t++) {
      VkSemaphoreTypeCreateInfo ty = {.sType = VK_STRUCTURE_TYPE_SEMAPHORE_TYPE_CREATE_INFO, .semaphoreType = t ? VK_SEMAPHORE_TYPE_TIMELINE : VK_SEMAPHORE_TYPE_BINARY};
      VkPhysicalDeviceExternalSemaphoreInfo i = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_SEMAPHORE_INFO, .pNext = &ty, .handleType = SH[k].bit};
      VkExternalSemaphoreProperties o = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_SEMAPHORE_PROPERTIES};
      vkGetPhysicalDeviceExternalSemaphoreProperties(c.pd, &i, &o);
      printf("SEM type=%s handle=%s export=%d import=%d\n", t ? "timeline" : "binary", SH[k].n, !!(o.externalSemaphoreFeatures & VK_EXTERNAL_SEMAPHORE_FEATURE_EXPORTABLE_BIT),
             !!(o.externalSemaphoreFeatures & VK_EXTERNAL_SEMAPHORE_FEATURE_IMPORTABLE_BIT));
    }
    VkPhysicalDeviceExternalFenceInfo i = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_FENCE_INFO, .handleType = FH[k].bit};
    VkExternalFenceProperties o = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_FENCE_PROPERTIES};
    vkGetPhysicalDeviceExternalFenceProperties(c.pd, &i, &o);
    printf("FENCE handle=%s export=%d import=%d\n", FH[k].n, !!(o.externalFenceFeatures & VK_EXTERNAL_FENCE_FEATURE_EXPORTABLE_BIT),
           !!(o.externalFenceFeatures & VK_EXTERNAL_FENCE_FEATURE_IMPORTABLE_BIT));
  }
}

// ---- allocation checks ---------------------------------------------------------------------------------------------

// What an fd is: its link ("/dmabuf:..." for a dma-buf), its size, and whether the kernel takes a dma-buf call on it. That call
// can be refused by policy on a real dma-buf, so the link alone is enough.
static uint64_t fd_line(const char *id, int fd) {
  char p[64], link[128];
  snprintf(p, sizeof p, "/proc/self/fd/%d", fd);
  ssize_t n = readlink(p, link, sizeof link - 1);
  link[n < 0 ? 0 : n] = 0;
  nospace(link);
  off_t end = lseek(fd, 0, SEEK_END);
  lseek(fd, 0, SEEK_SET);
  struct dma_buf_sync s = {DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ};
  int r = ioctl(fd, DMA_BUF_IOCTL_SYNC, &s), e = r ? errno : 0;
  if (!r) { s.flags = DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ; ioctl(fd, DMA_BUF_IOCTL_SYNC, &s); }
  printf("FD id=%s link=%s size=0x%" PRIx64 " is_dma_buf=%d sync_call=%d errno=%d\n", id, link[0] ? link : "?", end < 0 ? 0 : (uint64_t)end,
         !r || strstr(link, "dmabuf"), !r, e);
  return end < 0 ? 0 : (uint64_t)end;
}

// Whether the CPU can map the fd, and, where Vulkan maps the memory too, whether both see the same bytes. A few words only.
static void mmap_line(const char *id, int fd, uint64_t size, volatile uint32_t *vk) {
  uint32_t *m = size ? mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) : MAP_FAILED;
  if (m == MAP_FAILED) {
    int e = size ? errno : EINVAL;
    void *ro = size ? mmap(NULL, size, PROT_READ, MAP_SHARED, fd, 0) : MAP_FAILED;
    printf("MMAP id=%s rw=0 errno=%d ro=%d\n", id, e, ro != MAP_FAILED);
    if (ro != MAP_FAILED) munmap(ro, size);
    return;
  }
  struct dma_buf_sync s = {DMA_BUF_SYNC_START | DMA_BUF_SYNC_RW};
  ioctl(fd, DMA_BUF_IOCTL_SYNC, &s);
  size_t last = size / 4 - 1;
  volatile uint32_t *w = m;
  w[0] = 0x5e17a11e, w[last] = 0x0dd5ea75;
  bool own = w[0] == 0x5e17a11e && w[last] == 0x0dd5ea75;
  s.flags = DMA_BUF_SYNC_END | DMA_BUF_SYNC_RW;
  ioctl(fd, DMA_BUF_IOCTL_SYNC, &s);
  printf("MMAP id=%s rw=1 write_read=%d", id, own);
  if (vk) printf(" same_as_vulkan_map=%d", vk[0] == 0x5e17a11e && vk[last] == 0x0dd5ea75);
  printf("\n");
  munmap(m, size);
}

static void type_names(const Ctx *c, uint32_t i) {
  VkMemoryPropertyFlags f = c->m.memoryTypes[i].propertyFlags;
  printf(" type=%u device_local=%d visible=%d", i, !!(f & VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT), !!(f & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT));
}
// Types a plain allocation may use: protected memory needs a device feature, lazy memory has no pages to share.
static bool usable(const Ctx *c, uint32_t bits, uint32_t i) {
  return bits >> i & 1 && !(c->m.memoryTypes[i].propertyFlags & (VK_MEMORY_PROPERTY_PROTECTED_BIT | VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT));
}

typedef struct { const char *id; int fmt; VkImageTiling tiling; int handle; const char *use; bool vendor; } ImgCase;  // vendor: the driver picks among its modifiers other than 0
#define DRM VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT
#define LIN VK_IMAGE_TILING_LINEAR
#define OPT VK_IMAGE_TILING_OPTIMAL
// Controls first (no handle). The optimal ones ask whether the vendor's own compressed images can be handed out as they are.
static const ImgCase IMGS[] = {
    {"lin_none_bgra8", 0, LIN, H_NONE, "plain", false},      {"drm_dma_bgra8", 0, DRM, H_DMABUF, "plain", false},       {"lin_dma_bgra8", 0, LIN, H_DMABUF, "plain", false},
    {"lin_opq_bgra8", 0, LIN, H_OPAQUE, "plain", false},     {"drm_dma_rgba8", 1, DRM, H_DMABUF, "plain", false},       {"lin_opq_rgba8", 1, LIN, H_OPAQUE, "plain", false},
    {"drm_dma_rgba16f", 3, DRM, H_DMABUF, "plain", false},   {"lin_opq_rgba16f", 3, LIN, H_OPAQUE, "plain", false},     {"drm_dma_r32f", 4, DRM, H_DMABUF, "plain", false},
    {"lin_opq_r32f", 4, LIN, H_OPAQUE, "plain", false},      {"drm_dma_bgra8_all", 0, DRM, H_DMABUF, "all", false},     {"lin_opq_bgra8_all", 0, LIN, H_OPAQUE, "all", false},
    {"drm_vendor_bgra8", 0, DRM, H_DMABUF, "plain", true},
    {"opt_none_bgra8", 0, OPT, H_NONE, "plain", false},      {"opt_dma_bgra8", 0, OPT, H_DMABUF, "plain", false},       {"opt_opq_bgra8", 0, OPT, H_OPAQUE, "plain", false},
};

// The modifiers `k`'s image is made with: 0, or each of the vendor's own that the queries take for it.
static uint32_t modifiers_of(const Ctx *c, const ImgCase *k, const Use *u, uint64_t out[64]) {
  static Feats ft;
  uint32_t n = 0;
  Ans a;
  out[0] = 0;  // DRM_FORMAT_MOD_LINEAR
  if (!k->vendor) return 1;
  features(c, FMTS[k->fmt].vk, &ft);
  for (uint32_t i = 0; i < ft.mods; i++)
    if (ft.mod[i].mod && !ask(c, &FMTS[k->fmt], DRM, ft.mod[i].mod, &HANDLES[k->handle], u->usage, u->flags, &a) && can(&a, X_EXPORT)) out[n++] = ft.mod[i].mod;
  return n;
}

static VkResult make_image(const Ctx *c, const ImgCase *k, const Use *u, VkImage *img) {
  const Fmt *f = &FMTS[k->fmt];
  uint64_t mods[64];
  VkImageFormatListCreateInfo list = {.sType = VK_STRUCTURE_TYPE_IMAGE_FORMAT_LIST_CREATE_INFO, .viewFormatCount = 2, .pViewFormats = f->view};
  VkImageDrmFormatModifierListCreateInfoEXT dm = {.sType = VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_LIST_CREATE_INFO_EXT,
                                                  .pDrmFormatModifiers = mods};
  VkExternalMemoryImageCreateInfo x = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO, .handleTypes = HANDLES[k->handle].bit};
  VkImageCreateInfo i = {.sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .flags = u->flags, .imageType = VK_IMAGE_TYPE_2D, .format = f->vk,
                         .extent = {W, H, 1}, .mipLevels = 1, .arrayLayers = 1, .samples = 1, .tiling = k->tiling, .usage = u->usage};
  if (u->flags & VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT) { list.pNext = i.pNext; i.pNext = &list; }
  if (k->tiling == DRM) { dm.drmFormatModifierCount = modifiers_of(c, k, u, mods); dm.pNext = i.pNext; i.pNext = &dm; }
  if (k->handle) { x.pNext = i.pNext; i.pNext = &x; }
  return vkCreateImage(c->d, &i, NULL, img);
}

// Allocates `size` bytes of `type` for `img` or `buf`, exportable as `h`; prints the end of the ALLOC line.
static VkDeviceMemory alloc_for(const Ctx *c, VkImage img, VkBuffer buf, uint64_t size, uint32_t type, const Handle *h) {
  VkMemoryDedicatedAllocateInfo de = {.sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, .image = img, .buffer = buf};
  VkExportMemoryAllocateInfo ex = {.sType = VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO, .pNext = &de, .handleTypes = h->bit};
  VkMemoryAllocateInfo mi = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = h->bit ? (void *)&ex : (void *)&de, .allocationSize = size, .memoryTypeIndex = type};
  VkDeviceMemory m = VK_NULL_HANDLE;
  VkResult r = vkAllocateMemory(c->d, &mi, NULL, &m);
  if (r) { printf(" result=%s call=vkAllocateMemory\n", res(r)); return VK_NULL_HANDLE; }
  r = img ? vkBindImageMemory(c->d, img, m, 0) : vkBindBufferMemory(c->d, buf, m, 0);
  printf(" result=%s call=%s\n", res(r), r ? "bind" : "all");
  if (r) { vkFreeMemory(c->d, m, NULL); return VK_NULL_HANDLE; }
  return m;
}

// The fd of `m`, and every check on it. Returns the fd, -1 without one.
static int export_checks(const Ctx *c, const char *id, VkDeviceMemory m, uint64_t size, uint32_t type, const Handle *h) {
  if (!c->get_fd) { printf("FD id=%s result=no_vkGetMemoryFdKHR\n", id); return -1; }
  int fd = -1;
  VkMemoryGetFdInfoKHR gi = {.sType = VK_STRUCTURE_TYPE_MEMORY_GET_FD_INFO_KHR, .memory = m, .handleType = h->bit};
  VkResult r = c->get_fd(c->d, &gi, &fd);
  if (r || fd < 0) { printf("FD id=%s result=%s\n", id, res(r)); return -1; }
  uint64_t len = fd_line(id, fd);
  void *vk = NULL;
  bool visible = c->m.memoryTypes[type].propertyFlags & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT;
  if (visible && vkMapMemory(c->d, m, 0, VK_WHOLE_SIZE, 0, &vk)) vk = NULL;
  uint64_t n = len && len < size ? len : size & ~3ull;
  mmap_line(id, fd, n, vk);
  if (vk) vkUnmapMemory(c->d, m);
  if (h == &HANDLES[H_DMABUF] && c->fd_props) {
    VkMemoryFdPropertiesKHR p = {.sType = VK_STRUCTURE_TYPE_MEMORY_FD_PROPERTIES_KHR};
    r = c->fd_props(c->d, h->bit, fd, &p);
    printf("REIMPORT id=%s step=types result=%s typebits=0x%x\n", id, res(r), p.memoryTypeBits);
  }
  return fd;
}

// A second image over the same memory, as the runtime makes a surface's planes (each on its own import).
static void reimport(const Ctx *c, const ImgCase *k, const Use *u, int fd, uint64_t size, uint32_t type) {
  VkImage img;
  VkResult r = make_image(c, k, u, &img);
  if (r) { printf("REIMPORT id=%s step=image result=%s\n", k->id, res(r)); close(fd); return; }
  VkMemoryDedicatedAllocateInfo de = {.sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, .image = img};
  VkImportMemoryFdInfoKHR im = {.sType = VK_STRUCTURE_TYPE_IMPORT_MEMORY_FD_INFO_KHR, .pNext = &de, .handleType = HANDLES[k->handle].bit, .fd = fd};
  VkMemoryAllocateInfo mi = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &im, .allocationSize = size, .memoryTypeIndex = type};
  VkDeviceMemory m;
  r = vkAllocateMemory(c->d, &mi, NULL, &m);  // on success the driver owns the fd
  if (r) { printf("REIMPORT id=%s step=import result=%s\n", k->id, res(r)); close(fd); }
  else {
    r = vkBindImageMemory(c->d, img, m, 0);
    printf("REIMPORT id=%s step=bind result=%s\n", k->id, res(r));
  }
  vkDestroyImage(c->d, img, NULL);
  if (!r) vkFreeMemory(c->d, m, NULL);
}

static const Use *use_named(const char *n) {
  for (size_t i = 0; i < COUNT(USES); i++)
    if (!strcmp(USES[i].name, n)) return &USES[i];
  abort();
}

static void case_alloc_image(int at) {
  Ctx c;
  const ImgCase *k = &IMGS[at];
  const Use *u = use_named(k->use);
  const Handle *h = &HANDLES[k->handle];
  if (!open_device(&c)) return;
  if (!has(&c, h) || (k->tiling == DRM && !c.ext[E_DRM])) { printf("ALLOC id=%s result=no_extension\n", k->id); return; }
  Ans a;  // Vulkan allows the create only where the query takes it; asked at the call, so a crash is not our mistake
  uint64_t mods[64];
  if (!modifiers_of(&c, k, u, mods)) { printf("ALLOC id=%s result=no_vendor_modifier\n", k->id); return; }
  VkResult r = ask(&c, &FMTS[k->fmt], k->tiling, mods[0], h, u->usage, u->flags, &a);
  if (r || (h->bit && !can(&a, X_EXPORT))) { printf("ALLOC id=%s result=%s call=query export=%d\n", k->id, res(r), can(&a, X_EXPORT)); return; }
  VkImage img;
  if ((r = make_image(&c, k, u, &img))) { printf("ALLOC id=%s result=%s call=vkCreateImage\n", k->id, res(r)); return; }
  VkMemoryDedicatedRequirements dr = {.sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_REQUIREMENTS};
  VkMemoryRequirements2 mr = {.sType = VK_STRUCTURE_TYPE_MEMORY_REQUIREMENTS_2, .pNext = &dr};
  VkImageMemoryRequirementsInfo2 ri = {.sType = VK_STRUCTURE_TYPE_IMAGE_MEMORY_REQUIREMENTS_INFO_2, .image = img};
  vkGetImageMemoryRequirements2(c.d, &ri, &mr);
  const VkMemoryRequirements *q = &mr.memoryRequirements;
  printf("ALLOC id=%s step=needs size=0x%" PRIx64 " align=0x%" PRIx64 " typebits=0x%x dedicated_prefers=%d dedicated_requires=%d\n", k->id, q->size, q->alignment,
         q->memoryTypeBits, dr.prefersDedicatedAllocation, dr.requiresDedicatedAllocation);
  if (k->tiling != OPT) {
    VkImageSubresource s = {.aspectMask = k->tiling == DRM ? VK_IMAGE_ASPECT_MEMORY_PLANE_0_BIT_EXT : VK_IMAGE_ASPECT_COLOR_BIT};
    VkSubresourceLayout l;
    vkGetImageSubresourceLayout(c.d, img, &s, &l);
    printf("ALLOC id=%s step=layout offset=0x%" PRIx64 " row_pitch=0x%" PRIx64 " size=0x%" PRIx64 " packed_pitch=0x%x\n", k->id, l.offset, l.rowPitch, l.size,
           W * FMTS[k->fmt].bpp);
  }
  if (k->tiling == DRM && c.modifier) {
    VkImageDrmFormatModifierPropertiesEXT p = {.sType = VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_PROPERTIES_EXT};
    r = c.modifier(c.d, img, &p);
    printf("ALLOC id=%s step=modifier result=%s modifier=0x%" PRIx64 "\n", k->id, res(r), p.drmFormatModifier);
  }
  // An image is bound once, so each memory type gets an image of its own.
  for (uint32_t t = 0; t < c.m.memoryTypeCount; t++) {
    if (!usable(&c, q->memoryTypeBits, t)) continue;
    if (!img && (r = make_image(&c, k, u, &img))) { printf("ALLOC id=%s result=%s call=vkCreateImage\n", k->id, res(r)); return; }
    printf("ALLOC id=%s step=memory", k->id);
    type_names(&c, t);
    VkDeviceMemory m = alloc_for(&c, img, VK_NULL_HANDLE, q->size, t, h);
    if (m && h->bit) {
      int fd = export_checks(&c, k->id, m, q->size, t, h);
      if (fd >= 0) reimport(&c, k, u, fd, q->size, t);
    }
    vkDestroyImage(c.d, img, NULL);
    img = VK_NULL_HANDLE;
    if (m) vkFreeMemory(c.d, m, NULL);
  }
  if (img) vkDestroyImage(c.d, img, NULL);
}

static void case_alloc_buffer(int handle) {
  Ctx c;
  const Handle *h = &HANDLES[handle];
  char id[32];
  snprintf(id, sizeof id, "buf_%s", h->name);
  if (!open_device(&c)) return;
  if (!has(&c, h)) { printf("ALLOC id=%s result=no_extension\n", id); return; }
  VkBufferUsageFlags usage = RUNTIME_BUFFER & ~B(SHADER_DEVICE_ADDRESS);  // that feature is not enabled here
  if (!buffers_export(&c, h, usage)) { printf("ALLOC id=%s result=not_exportable call=query\n", id); return; }
  VkExternalMemoryBufferCreateInfo x = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_BUFFER_CREATE_INFO, .handleTypes = h->bit};
  VkBufferCreateInfo bi = {.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .pNext = &x, .size = PAGE_UP(BUF_BYTES), .usage = usage};
  uint32_t bits = ~0u;
  for (uint32_t t = 0; t < c.m.memoryTypeCount; t++) {
    if (!usable(&c, bits, t)) continue;
    VkBuffer b;
    VkResult r = vkCreateBuffer(c.d, &bi, NULL, &b);
    if (r) { printf("ALLOC id=%s result=%s call=vkCreateBuffer\n", id, res(r)); return; }
    VkMemoryRequirements q;
    vkGetBufferMemoryRequirements(c.d, b, &q);
    if (bits == ~0u) printf("ALLOC id=%s step=needs size=0x%" PRIx64 " align=0x%" PRIx64 " typebits=0x%x\n", id, q.size, q.alignment, q.memoryTypeBits);
    bits = q.memoryTypeBits;
    VkDeviceMemory m = VK_NULL_HANDLE;
    if (usable(&c, bits, t)) {
      printf("ALLOC id=%s step=memory", id);
      type_names(&c, t);
      m = alloc_for(&c, VK_NULL_HANDLE, b, q.size, t, h);
      int fd = m ? export_checks(&c, id, m, q.size, t, h) : -1;
      if (fd >= 0) close(fd);
    }
    vkDestroyBuffer(c.d, b, NULL);
    if (m) vkFreeMemory(c.d, m, NULL);
  }
}

// A memfd mapped shared, as iDroid's surface memory is: does Vulkan take the pages, and a linear image over them?
static void case_alloc_host(int fi) {
  Ctx c;
  const Fmt *f = &FMTS[fi];
  const Handle *h = &HANDLES[H_HOST];
  if (!open_device(&c)) return;
  if (!has(&c, h) || !c.host_props) { printf("HOST f=%s result=no_extension\n", f->name); return; }
  size_t len = PAGE_UP((uint64_t)W * H * f->bpp) + 65536;
  int fd = memfd_create("memq", MFD_CLOEXEC);
  void *p = fd >= 0 && !ftruncate(fd, (off_t)len) ? mmap(NULL, len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) : MAP_FAILED;
  if (p == MAP_FAILED) { printf("HOST f=%s result=errno%d call=memfd\n", f->name, errno); return; }
  VkMemoryHostPointerPropertiesEXT hp = {.sType = VK_STRUCTURE_TYPE_MEMORY_HOST_POINTER_PROPERTIES_EXT};
  VkResult r = c.host_props(c.d, h->bit, p, &hp);
  printf("HOST f=%s step=types result=%s typebits=0x%x\n", f->name, res(r), hp.memoryTypeBits);
  if (r) return;
  Ans a;
  r = ask(&c, f, LIN, 0, h, PLAIN, 0, &a);
  if (r || !can(&a, X_IMPORT)) { printf("HOST f=%s step=query result=%s import=%d\n", f->name, res(r), can(&a, X_IMPORT)); return; }
  ImgCase k = {"host", fi, LIN, H_HOST, "plain", false};
  for (uint32_t t = 0; t < c.m.memoryTypeCount; t++) {
    if (!usable(&c, hp.memoryTypeBits, t)) continue;
    VkImage img;
    if ((r = make_image(&c, &k, use_named(k.use), &img))) { printf("HOST f=%s result=%s call=vkCreateImage\n", f->name, res(r)); return; }
    VkMemoryRequirements q;
    vkGetImageMemoryRequirements(c.d, img, &q);
    VkImportMemoryHostPointerInfoEXT im = {.sType = VK_STRUCTURE_TYPE_IMPORT_MEMORY_HOST_POINTER_INFO_EXT, .handleType = h->bit, .pHostPointer = p};
    VkMemoryAllocateInfo mi = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &im, .allocationSize = len, .memoryTypeIndex = t};
    VkDeviceMemory m = VK_NULL_HANDLE;
    const char *call = "types";
    r = VK_ERROR_FEATURE_NOT_PRESENT;
    if (q.memoryTypeBits >> t & 1 && q.size <= len) {
      call = "import", r = vkAllocateMemory(c.d, &mi, NULL, &m);
      if (!r) call = "bind", r = vkBindImageMemory(c.d, img, m, 0);
    }
    printf("HOST f=%s step=memory", f->name);
    type_names(&c, t);
    printf(" image_size=0x%" PRIx64 " image_typebits=0x%x last_call=%s result=%s\n", q.size, q.memoryTypeBits, call, res(r));
    vkDestroyImage(c.d, img, NULL);
    if (m) vkFreeMemory(c.d, m, NULL);
  }
}

// ---- AHardwareBuffer -----------------------------------------------------------------------------------------------

typedef struct { int version, num_fds, num_ints, data[]; } Native;  // native_handle_t, not in the NDK
typedef const Native *(*GetNative)(const AHardwareBuffer *);

#define GPU_IMAGE (AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE | AHARDWAREBUFFER_USAGE_GPU_COLOR_OUTPUT)
#define CPU_READ AHARDWAREBUFFER_USAGE_CPU_READ_OFTEN  // what Smelt's screen mode adds (platform/src/screen.rs USAGE)
#define CPU_RW (CPU_READ | AHARDWAREBUFFER_USAGE_CPU_WRITE_OFTEN)
typedef struct { const char *id; int fmt; uint64_t usage; } AhbCase;  // fmt -1: a BLOB
static const AhbCase AHBS[] = {
    {"ahb_rgba8_gpu", 1, GPU_IMAGE},      {"ahb_rgba8_read", 1, GPU_IMAGE | CPU_READ},  {"ahb_rgba8_rw", 1, GPU_IMAGE | CPU_RW},
    {"ahb_rgba8_rw_data", 1, GPU_IMAGE | CPU_RW | AHARDWAREBUFFER_USAGE_GPU_DATA_BUFFER},
    {"ahb_bgra8_gpu", 0, GPU_IMAGE},      {"ahb_bgra8_rw", 0, GPU_IMAGE | CPU_RW},
    {"ahb_rgba16f_gpu", 3, GPU_IMAGE},    {"ahb_rgba16f_rw", 3, GPU_IMAGE | CPU_RW},
    {"ahb_blob_gpu", -1, AHARDWAREBUFFER_USAGE_GPU_DATA_BUFFER}, {"ahb_blob_rw", -1, AHARDWAREBUFFER_USAGE_GPU_DATA_BUFFER | CPU_RW},
};

static void ahb_image(const Ctx *c, const char *id, const Fmt *f, AHardwareBuffer *b, const VkAndroidHardwareBufferPropertiesANDROID *p, const Use *u) {
  const Handle *h = &HANDLES[H_AHB];
  Ans a;
  VkResult r = ask(c, f, OPT, 0, h, u->usage, u->flags, &a);
  const char *call = "query";
  VkImage img = VK_NULL_HANDLE;
  VkDeviceMemory m = VK_NULL_HANDLE;
  if (!r && !can(&a, X_IMPORT)) r = VK_ERROR_FEATURE_NOT_PRESENT;
  if (!r) {
    ImgCase k = {id, (int)(f - FMTS), OPT, H_AHB, u->name, false};
    call = "vkCreateImage", r = make_image(c, &k, u, &img);
  }
  for (uint32_t t = 0; !r && !m && t < c->m.memoryTypeCount; t++) {
    if (!usable(c, p->memoryTypeBits, t)) continue;
    VkMemoryDedicatedAllocateInfo de = {.sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, .image = img};
    VkImportAndroidHardwareBufferInfoANDROID im = {.sType = VK_STRUCTURE_TYPE_IMPORT_ANDROID_HARDWARE_BUFFER_INFO_ANDROID, .pNext = &de, .buffer = b};
    VkMemoryAllocateInfo mi = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &im, .allocationSize = p->allocationSize, .memoryTypeIndex = t};
    call = "import", r = vkAllocateMemory(c->d, &mi, NULL, &m);
    if (!r) call = "bind", r = vkBindImageMemory(c->d, img, m, 0);
  }
  printf("AHBIMG id=%s use=%s last_call=%s result=%s\n", id, u->name, call, res(r));
  if (img) vkDestroyImage(c->d, img, NULL);
  if (m) vkFreeMemory(c->d, m, NULL);
}

static void case_ahb(int at) {
  Ctx c;
  const AhbCase *k = &AHBS[at];
  const Fmt *f = k->fmt < 0 ? NULL : &FMTS[k->fmt];
  uint32_t bpp = f ? f->bpp : 1;
  AHardwareBuffer_Desc d = {.width = f ? W : (uint32_t)PAGE_UP(BUF_BYTES), .height = f ? H : 1, .layers = 1,
                            .format = f ? f->ahb : AHARDWAREBUFFER_FORMAT_BLOB, .usage = k->usage};
  int supported = AHardwareBuffer_isSupported(&d);
  AHardwareBuffer *b = NULL;
  int e = AHardwareBuffer_allocate(&d, &b);
  printf("AHB id=%s format=0x%x usage=0x%" PRIx64 " is_supported=%d allocate=%d\n", k->id, d.format, k->usage, supported, e);
  if (e || !b) return;
  AHardwareBuffer_describe(b, &d);
  // Whether the picture is rows: fd size beside stride * height * bytes; a CPU lock answers only for a buffer with a CPU usage.
  printf("AHB id=%s step=describe stride=%u stride_bytes=0x%x packed=0x%" PRIx64 " usage=0x%" PRIx64 "\n", k->id, d.stride, d.stride * bpp,
         (uint64_t)d.stride * bpp * d.height, d.usage);
  if (k->usage & AHARDWAREBUFFER_USAGE_CPU_READ_MASK) {
    void *p = NULL;
    int32_t px = -1, row = -1;
    e = AHardwareBuffer_lockAndGetInfo(b, CPU_READ, -1, NULL, &p, &px, &row);
    printf("AHB id=%s step=lock result=%d bytes_per_pixel=%d bytes_per_row=%d rows_match=%d\n", k->id, e, px, row, !e && row > 0 && (uint32_t)row == d.stride * bpp);
    if (!e) AHardwareBuffer_unlock(b, NULL);
  }
  GetNative native = (GetNative)dlsym(RTLD_DEFAULT, "AHardwareBuffer_getNativeHandle");  // LL-NDK: as platform/hybrid-lib/src/reader.rs
  const Native *n = native ? native(b) : NULL;
  printf("AHB id=%s step=native symbol=%d fds=%d\n", k->id, !!native, n ? n->num_fds : -1);
  for (int i = 0; n && i < n->num_fds; i++) {
    char id[64];
    snprintf(id, sizeof id, "%s.fd%d", k->id, i);
    uint64_t len = fd_line(id, n->data[i]);
    if (!i) mmap_line(id, n->data[i], len, NULL);
  }
  if (!open_device(&c)) return;
  if (!c.ext[E_AHB] || !c.ahb_props) { printf("AHBVK id=%s result=no_extension\n", k->id); return; }
  VkAndroidHardwareBufferFormatPropertiesANDROID fp = {.sType = VK_STRUCTURE_TYPE_ANDROID_HARDWARE_BUFFER_FORMAT_PROPERTIES_ANDROID};
  VkAndroidHardwareBufferPropertiesANDROID p = {.sType = VK_STRUCTURE_TYPE_ANDROID_HARDWARE_BUFFER_PROPERTIES_ANDROID, .pNext = f ? &fp : NULL};
  VkResult r = c.ahb_props(c.d, b, &p);
  printf("AHBVK id=%s result=%s size=0x%" PRIx64 " typebits=0x%x", k->id, res(r), p.allocationSize, p.memoryTypeBits);
  if (f && !r) {
    static Feats ft;
    features(&c, f->vk, &ft);
    printf(" vk_format=%d external_format=0x%" PRIx64 " features=0x%x runtime_lacks=%s", fp.format, fp.externalFormat, fp.formatFeatures,
           feat(ft.optimal & kept(f->vk, PLAIN) & 0x7fffffff & ~(F2)fp.formatFeatures));  // this struct holds 32 bits
  }
  printf("\n");
  if (r) return;
  if (f) {
    if (fp.format != f->vk) printf("NOTE id=%s asked_vk_format=%d\n", k->id, f->vk);
    static const char *const T[] = {"color", "sampled", "plain", "plain+input", "plain+mutable", "plain+storage", "all"};
    for (size_t i = 0; i < COUNT(T); i++) ahb_image(&c, k->id, f, b, &p, use_named(T[i]));
    return;
  }
  VkExternalMemoryBufferCreateInfo x = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_BUFFER_CREATE_INFO, .handleTypes = HANDLES[H_AHB].bit};
  VkBufferCreateInfo bi = {.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .pNext = &x, .size = d.width, .usage = B(TRANSFER_SRC) | B(TRANSFER_DST) | B(STORAGE_BUFFER)};
  VkBuffer buf;
  if ((r = vkCreateBuffer(c.d, &bi, NULL, &buf))) { printf("AHBIMG id=%s use=buffer last_call=vkCreateBuffer result=%s\n", k->id, res(r)); return; }
  VkMemoryDedicatedAllocateInfo de = {.sType = VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, .buffer = buf};
  VkImportAndroidHardwareBufferInfoANDROID im = {.sType = VK_STRUCTURE_TYPE_IMPORT_ANDROID_HARDWARE_BUFFER_INFO_ANDROID, .pNext = &de, .buffer = b};
  VkMemoryAllocateInfo mi = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &im, .allocationSize = p.allocationSize};
  while (mi.memoryTypeIndex < c.m.memoryTypeCount && !usable(&c, p.memoryTypeBits, mi.memoryTypeIndex)) mi.memoryTypeIndex++;
  if (mi.memoryTypeIndex == c.m.memoryTypeCount) { printf("AHBIMG id=%s use=buffer last_call=types result=none\n", k->id); return; }
  VkDeviceMemory m;
  const char *call = "import";
  if (!(r = vkAllocateMemory(c.d, &mi, NULL, &m))) call = "bind", r = vkBindBufferMemory(c.d, buf, m, 0);
  printf("AHBIMG id=%s use=buffer last_call=%s result=%s\n", k->id, call, res(r));
}

// ---- the cases, each in its own process ----------------------------------------------------------------------------

typedef struct { char name[40]; void (*run)(int); int arg; } Case;

static size_t cases(Case *o) {
  size_t n = 0;
#define ADD(fn, i, ...) (snprintf(o[n].name, sizeof o[n].name, __VA_ARGS__), o[n].run = fn, o[n].arg = (int)(i), n++)
  ADD(case_caps, 0, "caps");
  for (size_t i = 0; i < COUNT(FMTS); i++) ADD(case_images, i, "images_%s", FMTS[i].name);
  for (size_t i = 0; i < COUNT(IMGS); i++) ADD(case_alloc_image, i, "%s", IMGS[i].id);
  ADD(case_alloc_buffer, H_DMABUF, "buf_dma_buf");
  ADD(case_alloc_buffer, H_OPAQUE, "buf_opaque_fd");
  for (size_t i = 0; i < COUNT(FMTS); i++) ADD(case_alloc_host, i, "host_%s", FMTS[i].name);
  for (size_t i = 0; i < COUNT(AHBS); i++) ADD(case_ahb, i, "%s", AHBS[i].id);
  return n;
}

// Runs one case; false = it hung.
static bool run(const Case *k) {
  fflush(stdout);
  pid_t pid = fork();
  if (pid < 0) { printf("CASE name=%s end=no_fork errno=%d\n", k->name, errno); return true; }
  if (!pid) {
    prctl(PR_SET_PDEATHSIG, SIGKILL);  // a stopped memq leaves no child behind
    k->run(k->arg);
    fflush(stdout);
    _exit(0);  // no clean-up of the driver: the kernel takes the memory back
  }
  int st = 0;
  for (int i = 0; i < CASE_S * 100; i++) {
    if (waitpid(pid, &st, WNOHANG) == pid) {
      if (WIFSIGNALED(st)) printf("\nCASE name=%s end=signal:%d\n", k->name, WTERMSIG(st));
      else printf("CASE name=%s end=exit:%d\n", k->name, WEXITSTATUS(st));
      return true;
    }
    usleep(10000);
  }
  kill(pid, SIGKILL);  // our own child, by its pid
  printf("\nCASE name=%s end=hung:%ds\nSTOP name=%s\n", k->name, CASE_S, k->name);
  return false;
}

int main(int n, char **a) {
  setvbuf(stdout, NULL, _IOLBF, 0);
  static Case k[64];
  size_t have = cases(k);
  if (n == 2 && !strcmp(a[1], "--list")) {
    for (size_t i = 0; i < have; i++) puts(k[i].name);
    return 0;
  }
  for (int i = 1; i < n; i++) {
    bool known = false;
    for (size_t j = 0; j < have; j++) known |= !strcmp(a[i], k[j].name);
    if (!known) { fprintf(stderr, "no case %s (memq --list)\n", a[i]); return 2; }
  }
  printf("MEMQ version=1 size=%dx%d cases=%zu\n", W, H, n > 1 ? (size_t)n - 1 : have);
  for (size_t j = 0; j < have; j++) {
    bool want = n < 2;
    for (int i = 1; i < n; i++) want |= !strcmp(a[i], k[j].name);
    if (want && !run(&k[j])) return 3;
  }
  puts("END");
  return 0;
}
