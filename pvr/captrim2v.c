// captrim2v: draw with two EXTERNAL SPIR-V modules made by iDroid's metal2vulkan (iOS render pipelines), through the
// VENDOR Vulkan driver, so vadump_gfx.so captures the vendor's own USC + PDS programs for them (vendor-compiler path).
// Our own small Vulkan app (not Apple's code). Built like captri: aarch64-linux-android33-clang -Wall -Wextra -Werror
// captrim2v.c -o captri -lvulkan -lm. The SPIR-V (iOS shaders) is never in git; it sits in the capture's push/ folder.
//
//   captri dir=D [att=3|1] [pbin=0|1] [pbout=o/vcomp.pbin] [small=0|1]
//   pad=N padsz=S  N (<=16) extra host-visible buffers of S*(i+1) bytes made right after the device (shift the VA layout)
//   vpe=E fpb=B fpe=F  push ranges vertex 0..E, fragment B..F (defaults 44, 44, 108 = the fixed pipeline's; F<=256,
//          multiples of 4): set from the shader's declared push block (gencaphome2.py reads it from the SPIR-V)
//   texhv=1  2x2 texture in host-visible memory, mapped, so vadump_gfx can read its page (default 0: device-local)
//   dir    folder with tri.vert.spv / tri.frag.spv (the names runcap.py checks): metal2vulkan's vertex and fragment
//          module of the pipeline fixed_vert_lph_spc + fixed_frag_lph_cph (the interface below is that pipeline's)
//   att    colour attachments: 3 = c0 B8G8R8A8_UNORM + c1 R16G16B16A16_SFLOAT + c2 R32_SFLOAT (write mask 0, as iOS), 1 = c0
//   pbin   1: after the picture, a second pipeline with VK_PIPELINE_CREATE_2_CAPTURE_DATA_BIT_KHR and its
//          VK_KHR_pipeline_binary data written to pbout (only if the device has the extension; never fails the run)
//   samples=S  1/2/4/8 (default 1): every colour attachment and the pipeline at S samples (MSAA)
//   resolve=1  (samples>1) c0 resolved in the subpass into a 1-sample B8G8R8A8 target, which is then read back;
//          samples>1 without resolve: no readback (NOREADBACK, RESULT FAIL), the dumps are the measurement
//   st0=0  storeOp DONT_CARE for c0 (default 1 = STORE); with resolve the resolve target is always STORE
//   small  1: descriptor arrays of 16 instead of metal2vulkan's 65536/4000 (only if the large layout is refused)
// Interface (metal2vulkan runtime-floor layout): set 0 empty; set 1 (UPDATE_AFTER_BIND_POOL) b0 sampled image[65536],
// b1 storage image[65536], b2-b4 sampler[4000], b5 uniform texel buffer[65536], b6 storage texel buffer[65536]
// (all UPDATE_AFTER_BIND | UPDATE_UNUSED_WHILE_PENDING | PARTIALLY_BOUND), b7 storage buffer (texture residency bits).
// Push constants: vertex 0..44 (u64 ptr matrix @0, u64 ptr texcoord transform @8, u32 null-flag @40), fragment 44..108
// (u64 ptr A @48 (half opacity at +0x94), u64 ptr B @56 (float lod bias at +0), uvec2 @64 (texture id, format),
// uvec2 @72 (sampler id, flags), u32 null-flag @104). Every pointer is read at ptr + 0x80000000 + offset, so the pushed
// value is the buffer device address minus 0x80000000. Vertex buffer binding 0, stride 48: loc0 RGBA32F @0,
// loc1 RG32F @16, loc2 RGBA16F @32. Blend c0: ONE, ONE_MINUS_SRC_ALPHA (rgb and a), add (premultiplied over).
// Scene: c0 cleared to 0xff000040 (bytes B,G,R,A = 40 00 00 ff), one quad x,y in [-0.5,0.5] NDC (pixels 8..23 of 32),
// identity matrix, texture 0 = 2x2 RGBA8 0xff2060a0 (alpha 1), residency bit 0 set, opacity 1.0: the fragment gives
// (a, a, a, a) * opacity = (1,1,1,1), so the quad is 0xffffffff and the rest the clear word. Prints WORDS, ROW, RESULT.
#include <vulkan/vulkan.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define W 32u
#define H 32u
#define CLEAR_WORD 0xff000040u
#define QUAD_WORD 0xffffffffu
#define BIAS 0x80000000ull

// VK_KHR_pipeline_binary is newer than the NDK's vulkan_core.h (header 275): the few pieces used, from the registry.
#define PB_EXT "VK_KHR_pipeline_binary"
#define ST_PB_FEATURES ((VkStructureType)1000483000)
#define ST_PB_CREATE_INFO ((VkStructureType)1000483001)
#define ST_PB_KEY ((VkStructureType)1000483003)
#define ST_PB_DATA_INFO ((VkStructureType)1000483006)
#define ST_PB_HANDLES_INFO ((VkStructureType)1000483009)
#define CREATE_2_CAPTURE_DATA 0x80000000ull
typedef uint64_t PBHandle;
typedef struct { VkStructureType sType; void *pNext; VkBool32 pipelineBinaries; } PBFeatures;
typedef struct { VkStructureType sType; const void *pNext; const void *pKeysAndDataInfo; VkPipeline pipeline; const void *pPipelineCreateInfo; } PBCreateInfo;
typedef struct { VkStructureType sType; const void *pNext; uint32_t pipelineBinaryCount; PBHandle *pPipelineBinaries; } PBHandlesInfo;
typedef struct { VkStructureType sType; const void *pNext; PBHandle pipelineBinary; } PBDataInfo;
typedef struct { VkStructureType sType; void *pNext; uint32_t keySize; uint8_t key[32]; } PBKey;
typedef VkResult (*PFN_CreatePB)(VkDevice, const PBCreateInfo *, const VkAllocationCallbacks *, PBHandlesInfo *);
typedef VkResult (*PFN_GetPBData)(VkDevice, const PBDataInfo *, PBKey *, size_t *, void *);

static const char *DIR = ".", *PBOUT = "o/vcomp.pbin";
static uint32_t ATT = 3, PBIN = 0, SMALL = 0, PAD = 0, PADSZ = 0x10000, TEXHV = 0, VPE = 44, FPB = 44, FPE = 108, SAMPLES = 1, RESOLVE = 0, ST0 = 1;

static int load(const char *name, uint32_t **code, size_t *len) {
  char p[512]; snprintf(p, sizeof p, "%s/%s", DIR, name); FILE *f = fopen(p, "rb"); if (!f) { printf("FAIL cannot open %s\n", p); return 1; }
  *code = malloc(1 << 20); *len = fread(*code, 1, 1 << 20, f); fclose(f); return *len == 0;
}
static int memtype(VkPhysicalDevice pd, uint32_t bits, VkMemoryPropertyFlags want) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return (int)i;
  return -1;
}
static int mkbuf(VkPhysicalDevice pd, VkDevice d, VkDeviceSize size, VkBufferUsageFlags use, VkBuffer *b, VkDeviceMemory *m, void **p) {
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = use}; CK(vkCreateBuffer(d, &bc, 0, b));
  VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, *b, &mr);
  int mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT); if (mt < 0) { printf("FAIL no host memory\n"); return 1; }
  VkMemoryAllocateFlagsInfo fl = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_FLAGS_INFO, .flags = VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT};
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = (use & VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT) ? &fl : 0,
    .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
  CK(vkAllocateMemory(d, &ma, 0, m)); CK(vkBindBufferMemory(d, *b, *m, 0)); CK(vkMapMemory(d, *m, 0, VK_WHOLE_SIZE, 0, p));
  memset(*p, 0, size); return 0;
}
static int mkimg(VkPhysicalDevice pd, VkDevice d, VkFormat f, uint32_t w, uint32_t h, VkImageUsageFlags use, VkImage *img, VkImageView *view, int hv, uint32_t ns) {
  VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = f, .extent = {w, h, 1}, .mipLevels = 1,
    .arrayLayers = 1, .samples = (VkSampleCountFlagBits)ns, .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = use, .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED};
  CK(vkCreateImage(d, &ii, 0, img)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, *img, &mr);
  int mt = hv ? memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT | VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT) : -1;
  if (hv && mt < 0) mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT);
  if (hv && mt < 0) { printf("FAIL texhv: no host-visible memory type for the image (bits 0x%x)\n", mr.memoryTypeBits); return 1; }
  if (mt < 0) mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
  VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindImageMemory(d, *img, m, 0));
  if (hv) { void *p; CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, &p)); printf("TEXMAP type %d size 0x%llx memtypes 0x%x\n", mt, (unsigned long long)mr.size, mr.memoryTypeBits); }
  VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = *img, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = f,
    .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
  CK(vkCreateImageView(d, &vi, 0, view)); return 0;
}
static void barrier(VkCommandBuffer cb, VkImage img, VkImageLayout from, VkImageLayout to, VkAccessFlags sa, VkAccessFlags da, VkPipelineStageFlags ss, VkPipelineStageFlags ds) {
  VkImageMemoryBarrier b = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = sa, .dstAccessMask = da, .oldLayout = from, .newLayout = to,
    .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = img, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
  vkCmdPipelineBarrier(cb, ss, ds, 0, 0, 0, 0, 0, 1, &b);
}

int main(int argc, char **argv) {
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='); if (!e) { printf("usage: see captrim2v.c\n"); return 2; } *e++ = 0; const char *o = argv[i]; uint32_t v = strtoul(e, 0, 0);
    if (!strcmp(o, "dir")) DIR = e; else if (!strcmp(o, "att")) ATT = v; else if (!strcmp(o, "pbin")) PBIN = v;
    else if (!strcmp(o, "pbout")) PBOUT = e; else if (!strcmp(o, "small")) SMALL = v;
    else if (!strcmp(o, "pad")) PAD = v; else if (!strcmp(o, "padsz")) PADSZ = v; else if (!strcmp(o, "texhv")) TEXHV = v;
    else if (!strcmp(o, "vpe")) VPE = v; else if (!strcmp(o, "fpb")) FPB = v; else if (!strcmp(o, "fpe")) FPE = v;
    else if (!strcmp(o, "samples")) SAMPLES = v; else if (!strcmp(o, "resolve")) RESOLVE = v; else if (!strcmp(o, "st0")) ST0 = v;
    else { printf("unknown option %s\n", o); return 2; }
  }
  if ((ATT != 1 && ATT != 3) || PAD > 16 || PADSZ < 4096 || PADSZ > (16u << 20) || TEXHV > 1
      || !VPE || VPE > 256 || FPB >= FPE || FPE > 256 || (VPE | FPB | FPE) & 3
      || (SAMPLES != 1 && SAMPLES != 2 && SAMPLES != 4 && SAMPLES != 8) || RESOLVE > (SAMPLES > 1) || ST0 > 1) { printf("bad option value\n"); return 2; }
  printf("CONFIGM2V att=%u pbin=%u small=%u pad=%u padsz=0x%x texhv=%u dir=%s\n", ATT, PBIN, SMALL, PAD, PADSZ, TEXHV, DIR);
  if (VPE != 44 || FPB != 44 || FPE != 108) printf("CONFIGPUSH vertex 0..%u fragment %u..%u\n", VPE, FPB, FPE);
  if (SAMPLES != 1 || ST0 != 1) printf("CONFIGMSAA samples=%u resolve=%u st0=%u\n", SAMPLES, RESOLVE, ST0);

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_2};
  VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd);
  VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp);
  printf("DEVICE %s api %u.%u.%u driver 0x%x\n", pp.deviceName, VK_VERSION_MAJOR(pp.apiVersion), VK_VERSION_MINOR(pp.apiVersion), VK_VERSION_PATCH(pp.apiVersion), pp.driverVersion);
  if (SAMPLES != 1) { VkSampleCountFlags sc = pp.limits.framebufferColorSampleCounts; printf("MSAA colour sample counts 0x%x\n", sc);
    if (!(sc & SAMPLES)) { printf("FAIL samples=%u not supported\n", SAMPLES); return 7; } }
  if (pp.apiVersion < VK_API_VERSION_1_2) { printf("FAIL device below Vulkan 1.2\n"); return 7; }

  // what the device has: Vulkan 1.2 features (device address, descriptor indexing), limits, pipeline binary
  VkPhysicalDeviceVulkan12Features h12 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES};
  VkPhysicalDeviceFeatures2 hf = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &h12}; vkGetPhysicalDeviceFeatures2(pd, &hf);
  VkPhysicalDeviceDescriptorIndexingProperties dip = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DESCRIPTOR_INDEXING_PROPERTIES};
  VkPhysicalDeviceProperties2 hp = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2, .pNext = &dip}; vkGetPhysicalDeviceProperties2(pd, &hp);
  printf("FEATURES int64=%u bda=%u rtarray=%u partial=%u unusedpending=%u uab_sampled=%u uab_storageimg=%u uab_utexel=%u uab_stexel=%u\n",
    hf.features.shaderInt64, h12.bufferDeviceAddress, h12.runtimeDescriptorArray, h12.descriptorBindingPartiallyBound, h12.descriptorBindingUpdateUnusedWhilePending,
    h12.descriptorBindingSampledImageUpdateAfterBind, h12.descriptorBindingStorageImageUpdateAfterBind, h12.descriptorBindingUniformTexelBufferUpdateAfterBind,
    h12.descriptorBindingStorageTexelBufferUpdateAfterBind);
  printf("LIMITS uab sampled=%u storageimg=%u samplers=%u perstage=%u\n", dip.maxDescriptorSetUpdateAfterBindSampledImages,
    dip.maxDescriptorSetUpdateAfterBindStorageImages, dip.maxDescriptorSetUpdateAfterBindSamplers, dip.maxPerStageUpdateAfterBindResources);
  if (!hf.features.shaderInt64 || !h12.bufferDeviceAddress || !h12.runtimeDescriptorArray || !h12.descriptorBindingPartiallyBound
      || !h12.descriptorBindingUpdateUnusedWhilePending || !h12.descriptorBindingSampledImageUpdateAfterBind || !h12.descriptorBindingStorageImageUpdateAfterBind
      || !h12.descriptorBindingUniformTexelBufferUpdateAfterBind || !h12.descriptorBindingStorageTexelBufferUpdateAfterBind) { printf("FAIL missing feature\n"); return 7; }
  uint32_t ne = 0; vkEnumerateDeviceExtensionProperties(pd, 0, &ne, 0); VkExtensionProperties *ep = calloc(ne, sizeof *ep); vkEnumerateDeviceExtensionProperties(pd, 0, &ne, ep);
  int has_pb = 0, has_m5 = 0; for (uint32_t i = 0; i < ne; i++) { if (!strcmp(ep[i].extensionName, PB_EXT)) has_pb = 1; if (!strcmp(ep[i].extensionName, VK_KHR_MAINTENANCE_5_EXTENSION_NAME)) has_m5 = 1; }
  PBFeatures pbf = {.sType = ST_PB_FEATURES};
  if (PBIN && has_pb && has_m5) { VkPhysicalDeviceFeatures2 q = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &pbf}; vkGetPhysicalDeviceFeatures2(pd, &q); }
  int use_pb = PBIN && has_pb && has_m5 && pbf.pipelineBinaries;
  printf("PIPELINE_BINARY ext=%d maintenance5=%d feature=%u used=%d\n", has_pb, has_m5, pbf.pipelineBinaries, use_pb);

  VkPhysicalDeviceMaintenance5FeaturesKHR m5f = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_5_FEATURES_KHR, .maintenance5 = VK_TRUE};
  pbf.pNext = &m5f; pbf.pipelineBinaries = VK_TRUE;
  VkPhysicalDeviceVulkan12Features e12 = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .pNext = use_pb ? (void *)&pbf : 0,
    .bufferDeviceAddress = VK_TRUE, .runtimeDescriptorArray = VK_TRUE, .descriptorBindingPartiallyBound = VK_TRUE, .descriptorBindingUpdateUnusedWhilePending = VK_TRUE,
    .descriptorBindingSampledImageUpdateAfterBind = VK_TRUE, .descriptorBindingStorageImageUpdateAfterBind = VK_TRUE,
    .descriptorBindingUniformTexelBufferUpdateAfterBind = VK_TRUE, .descriptorBindingStorageTexelBufferUpdateAfterBind = VK_TRUE, .descriptorIndexing = h12.descriptorIndexing};
  VkPhysicalDeviceFeatures2 ef = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &e12}; ef.features.shaderInt64 = VK_TRUE;
  const char *exts[2] = {VK_KHR_MAINTENANCE_5_EXTENSION_NAME, PB_EXT};
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &ef, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc,
    .enabledExtensionCount = use_pb ? 2 : 0, .ppEnabledExtensionNames = exts};
  VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  // pad: PAD extra host-visible buffers of PADSZ*(i+1) bytes, kept alive, before every other resource (shifts the VA layout)
  for (uint32_t i = 0; i < PAD; i++) { VkBuffer pb; VkDeviceMemory pm; void *pp; if (mkbuf(pd, d, (VkDeviceSize)PADSZ * (i + 1), VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, &pb, &pm, &pp)) return 1; }

  // targets
  VkFormat fmt[3] = {VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R16G16B16A16_SFLOAT, VK_FORMAT_R32_SFLOAT};
  VkImage img[4]; VkImageView view[4]; VkSampleCountFlagBits ns = (VkSampleCountFlagBits)SAMPLES;
  for (uint32_t k = 0; k < ATT; k++)
    if (mkimg(pd, d, fmt[k], W, H, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | (k || SAMPLES > 1 ? 0 : VK_IMAGE_USAGE_TRANSFER_SRC_BIT), &img[k], &view[k], 0, SAMPLES)) return 1;
  if (RESOLVE && mkimg(pd, d, fmt[0], W, H, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT, &img[ATT], &view[ATT], 0, 1)) return 1;
  VkAttachmentDescription at[4]; VkAttachmentReference cref[3], rref[3];
  for (uint32_t k = 0; k < ATT; k++) {
    at[k] = (VkAttachmentDescription){0, fmt[k], ns, VK_ATTACHMENT_LOAD_OP_CLEAR, k || !ST0 ? VK_ATTACHMENT_STORE_OP_DONT_CARE : VK_ATTACHMENT_STORE_OP_STORE,
      VK_ATTACHMENT_LOAD_OP_DONT_CARE, VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_IMAGE_LAYOUT_UNDEFINED, k || SAMPLES > 1 ? VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL : VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL};
    cref[k] = (VkAttachmentReference){k, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL}; rref[k] = (VkAttachmentReference){VK_ATTACHMENT_UNUSED, VK_IMAGE_LAYOUT_UNDEFINED};
  }
  if (RESOLVE) { at[ATT] = (VkAttachmentDescription){0, fmt[0], VK_SAMPLE_COUNT_1_BIT, VK_ATTACHMENT_LOAD_OP_DONT_CARE, VK_ATTACHMENT_STORE_OP_STORE,
      VK_ATTACHMENT_LOAD_OP_DONT_CARE, VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL};
    rref[0] = (VkAttachmentReference){ATT, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL}; }
  VkSubpassDescription sp = {0, VK_PIPELINE_BIND_POINT_GRAPHICS, .colorAttachmentCount = ATT, .pColorAttachments = cref, .pResolveAttachments = RESOLVE ? rref : 0};
  VkRenderPassCreateInfo rpc = {VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, .attachmentCount = ATT + RESOLVE, .pAttachments = at, .subpassCount = 1, .pSubpasses = &sp};
  VkRenderPass rp; CK(vkCreateRenderPass(d, &rpc, 0, &rp));
  VkFramebufferCreateInfo fbc = {VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO, .renderPass = rp, .attachmentCount = ATT + RESOLVE, .pAttachments = view, .width = W, .height = H, .layers = 1};
  VkFramebuffer fb; CK(vkCreateFramebuffer(d, &fbc, 0, &fb));

  // metal2vulkan's pipeline layout
  uint32_t big = SMALL ? 16 : 65536, smp = SMALL ? 16 : 4000;
  VkDescriptorType ty[8] = {VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, VK_DESCRIPTOR_TYPE_SAMPLER, VK_DESCRIPTOR_TYPE_SAMPLER,
    VK_DESCRIPTOR_TYPE_SAMPLER, VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER};
  uint32_t cnt[8] = {big, big, smp, smp, smp, big, big, 1};
  VkDescriptorSetLayoutBinding lb[8]; VkDescriptorBindingFlags bf[8];
  for (uint32_t b = 0; b < 8; b++) {
    lb[b] = (VkDescriptorSetLayoutBinding){b, ty[b], cnt[b], VK_SHADER_STAGE_ALL, 0};
    bf[b] = b == 7 ? 0 : VK_DESCRIPTOR_BINDING_UPDATE_AFTER_BIND_BIT | VK_DESCRIPTOR_BINDING_UPDATE_UNUSED_WHILE_PENDING_BIT | VK_DESCRIPTOR_BINDING_PARTIALLY_BOUND_BIT;
  }
  VkDescriptorSetLayoutBindingFlagsCreateInfo lbf = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_BINDING_FLAGS_CREATE_INFO, .bindingCount = 8, .pBindingFlags = bf};
  VkDescriptorSetLayoutCreateInfo lc1 = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .pNext = &lbf, .flags = VK_DESCRIPTOR_SET_LAYOUT_CREATE_UPDATE_AFTER_BIND_POOL_BIT,
    .bindingCount = 8, .pBindings = lb};
  VkDescriptorSetLayoutCreateInfo lc0 = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO};
  VkDescriptorSetLayout sl[2]; CK(vkCreateDescriptorSetLayout(d, &lc0, 0, &sl[0])); CK(vkCreateDescriptorSetLayout(d, &lc1, 0, &sl[1]));
  VkPushConstantRange pcr[2] = {{VK_SHADER_STAGE_VERTEX_BIT, 0, VPE}, {VK_SHADER_STAGE_FRAGMENT_BIT, FPB, FPE - FPB}};
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 2, .pSetLayouts = sl, .pushConstantRangeCount = 2, .pPushConstantRanges = pcr};
  VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &plc, 0, &pl));

  // pipeline (twice when pbin: the second with CAPTURE_DATA, made after the picture so the dumped draw is a plain pipeline)
  uint32_t *vs, *fs; size_t vl, fl; if (load("tri.vert.spv", &vs, &vl) || load("tri.frag.spv", &fs, &fl)) return 1;
  VkShaderModuleCreateInfo smc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = vl, .pCode = vs}; VkShaderModule vm, fm;
  CK(vkCreateShaderModule(d, &smc, 0, &vm)); smc.codeSize = fl; smc.pCode = fs; CK(vkCreateShaderModule(d, &smc, 0, &fm));
  VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = vm, .pName = "main"},
    {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .module = fm, .pName = "main"}};
  VkVertexInputBindingDescription vbd = {0, 48, VK_VERTEX_INPUT_RATE_VERTEX};
  VkVertexInputAttributeDescription vad[3] = {{0, 0, VK_FORMAT_R32G32B32A32_SFLOAT, 0}, {1, 0, VK_FORMAT_R32G32_SFLOAT, 16}, {2, 0, VK_FORMAT_R16G16B16A16_SFLOAT, 32}};
  VkPipelineVertexInputStateCreateInfo vis = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO, .vertexBindingDescriptionCount = 1, .pVertexBindingDescriptions = &vbd,
    .vertexAttributeDescriptionCount = 3, .pVertexAttributeDescriptions = vad};
  VkPipelineInputAssemblyStateCreateInfo ias = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
  VkViewport vp = {0, 0, W, H, 0, 1}; VkRect2D sc = {{0, 0}, {W, H}};
  VkPipelineViewportStateCreateInfo vps = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .pViewports = &vp, .scissorCount = 1, .pScissors = &sc};
  VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .polygonMode = VK_POLYGON_MODE_FILL, .cullMode = VK_CULL_MODE_NONE, .lineWidth = 1};
  VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = ns};
  VkPipelineColorBlendAttachmentState cba[3] = {{VK_TRUE, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD,
    VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, 0xf}, {.colorWriteMask = 0}, {.colorWriteMask = 0}};
  VkPipelineColorBlendStateCreateInfo cbs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = ATT, .pAttachments = cba};
  VkGraphicsPipelineCreateInfo gpc = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .stageCount = 2, .pStages = st, .pVertexInputState = &vis,
    .pInputAssemblyState = &ias, .pViewportState = &vps, .pRasterizationState = &rs, .pMultisampleState = &ms, .pColorBlendState = &cbs, .layout = pl, .renderPass = rp};
  VkPipeline pi; CK(vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &pi)); printf("PIPELINE ok\n"); fflush(stdout);

  // data: one device-address buffer (matrix @0, texcoord transform @256, ptr A @512 (opacity half at +0x94), ptr B @768),
  // residency bits, vertices, a 2x2 texture, readback
  VkBuffer db, rb, vb, sb, ub, tb; VkDeviceMemory dm, rm, vm_, sm, um, tm; void *dp, *rp_, *vp_, *sp_, *up, *tp;
  if (mkbuf(pd, d, 4096, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT, &db, &dm, &dp)) return 1;
  float *mf = dp; mf[0] = mf[5] = mf[10] = mf[15] = 1; *(uint16_t *)((char *)dp + 512 + 0x94) = 0x3c00;
  VkBufferDeviceAddressInfo bai = {VK_STRUCTURE_TYPE_BUFFER_DEVICE_ADDRESS_INFO, .buffer = db}; uint64_t base = vkGetBufferDeviceAddress(d, &bai);
  printf("BDA 0x%llx\n", (unsigned long long)base);
  if (mkbuf(pd, d, 16384, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, &sb, &sm, &sp_)) return 1; ((uint32_t *)sp_)[0] = 1;
  if (mkbuf(pd, d, 6 * 48, VK_BUFFER_USAGE_VERTEX_BUFFER_BIT, &vb, &vm_, &vp_)) return 1;
  float quad[6][2] = {{-.5f, -.5f}, {.5f, -.5f}, {-.5f, .5f}, {.5f, -.5f}, {.5f, .5f}, {-.5f, .5f}};
  for (int t = 0; t < 6; t++) { float v[6] = {quad[t][0], quad[t][1], 0, 1, quad[t][0] + .5f, quad[t][1] + .5f}; memcpy((char *)vp_ + t * 48, v, sizeof v); }
  if (mkbuf(pd, d, W * H * 4, VK_BUFFER_USAGE_TRANSFER_DST_BIT, &rb, &rm, &rp_)) return 1;
  uint32_t *px = rp_; for (uint32_t i = 0; i < W * H; i++) px[i] = 0xdeadbeef;
  if (mkbuf(pd, d, 16, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &ub, &um, &up)) return 1; for (int i = 0; i < 4; i++) ((uint32_t *)up)[i] = 0xff2060a0u;
  (void)tb; (void)tm; (void)tp;
  VkImage tex; VkImageView tview; if (mkimg(pd, d, VK_FORMAT_R8G8B8A8_UNORM, 2, 2, VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT, &tex, &tview, (int)TEXHV, 1)) return 1;
  VkSamplerCreateInfo sci = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = VK_FILTER_NEAREST, .minFilter = VK_FILTER_NEAREST,
    .addressModeU = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .addressModeV = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .addressModeW = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE};
  VkSampler smp0; CK(vkCreateSampler(d, &sci, 0, &smp0));

  // descriptor set 1: b0[0] texture, b2[0] sampler, b7 residency bits (the rest left unwritten: PARTIALLY_BOUND)
  VkDescriptorPoolSize ps[6] = {{ty[0], big}, {ty[1], big}, {VK_DESCRIPTOR_TYPE_SAMPLER, 3 * smp}, {ty[5], big}, {ty[6], big}, {ty[7], 1}};
  VkDescriptorPoolCreateInfo dpc = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .flags = VK_DESCRIPTOR_POOL_CREATE_UPDATE_AFTER_BIND_BIT, .maxSets = 2, .poolSizeCount = 6, .pPoolSizes = ps};
  VkDescriptorPool dpool; CK(vkCreateDescriptorPool(d, &dpc, 0, &dpool));
  VkDescriptorSetAllocateInfo dsa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = dpool, .descriptorSetCount = 2, .pSetLayouts = sl};
  VkDescriptorSet ds[2]; CK(vkAllocateDescriptorSets(d, &dsa, ds));
  VkDescriptorImageInfo dii = {0, tview, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}, dsi = {smp0, 0, 0}; VkDescriptorBufferInfo dbi = {sb, 0, VK_WHOLE_SIZE};
  VkWriteDescriptorSet wr[3] = {{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[1], .dstBinding = 0, .descriptorCount = 1, .descriptorType = ty[0], .pImageInfo = &dii},
    {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[1], .dstBinding = 2, .descriptorCount = 1, .descriptorType = ty[2], .pImageInfo = &dsi},
    {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[1], .dstBinding = 7, .descriptorCount = 1, .descriptorType = ty[7], .pBufferInfo = &dbi}};
  vkUpdateDescriptorSets(d, 3, wr, 0, 0);

  VkCommandPoolCreateInfo cpc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cpc, 0, &cp));
  VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 3};
  VkCommandBuffer cb[3]; CK(vkAllocateCommandBuffers(d, &cai, cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe; CK(vkCreateFence(d, &fci, 0, &fe));
  VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1};

  // texture upload
  vkBeginCommandBuffer(cb[2], &bg);
  barrier(cb[2], tex, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 0, VK_ACCESS_TRANSFER_WRITE_BIT, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);
  VkBufferImageCopy tc = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {2, 2, 1}}; vkCmdCopyBufferToImage(cb[2], ub, tex, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &tc);
  barrier(cb[2], tex, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT,
    VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT);
  CK(vkEndCommandBuffer(cb[2])); si.pCommandBuffers = &cb[2];
  printf("SUBMIT upload\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));

  // render
  VkClearValue cv[3]; memset(cv, 0, sizeof cv); cv[0].color.float32[2] = 0x40 / 255.0f; cv[0].color.float32[3] = 1;
  VkRenderPassBeginInfo rbi = {VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, .renderPass = rp, .framebuffer = fb, .renderArea = {{0, 0}, {W, H}}, .clearValueCount = ATT, .pClearValues = cv};
  uint8_t pc[256]; memset(pc, 0, sizeof pc);
  uint64_t p0 = base - BIAS, p1 = base + 256 - BIAS, pa = base + 512 - BIAS, pb = base + 768 - BIAS;
  memcpy(pc + 0, &p0, 8); memcpy(pc + 8, &p1, 8); memcpy(pc + 48, &pa, 8); memcpy(pc + 56, &pb, 8); // ids, flags, null-flags 0
  vkBeginCommandBuffer(cb[0], &bg); vkCmdBeginRenderPass(cb[0], &rbi, VK_SUBPASS_CONTENTS_INLINE);
  vkCmdBindPipeline(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pi);
  vkCmdBindDescriptorSets(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pl, 0, 2, ds, 0, 0);
  vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_VERTEX_BIT, 0, VPE, pc); vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_FRAGMENT_BIT, FPB, FPE - FPB, pc + FPB);
  VkDeviceSize off = 0; vkCmdBindVertexBuffers(cb[0], 0, 1, &vb, &off);
  vkCmdDraw(cb[0], 6, 1, 0, 0);
  vkCmdEndRenderPass(cb[0]); CK(vkEndCommandBuffer(cb[0])); si.pCommandBuffers = &cb[0];
  printf("SUBMIT render\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));
  if (SAMPLES > 1 && !RESOLVE) { printf("NOREADBACK samples=%u without resolve\nRESULT FAIL ok=0 bad=0\n", SAMPLES); fflush(stdout); return 1; }
  vkBeginCommandBuffer(cb[1], &bg);
  VkBufferImageCopy bic = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {W, H, 1}};
  vkCmdCopyImageToBuffer(cb[1], img[RESOLVE ? ATT : 0], VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, rb, 1, &bic);
  VkBufferMemoryBarrier bb = {VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT,
    .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .buffer = rb, .size = VK_WHOLE_SIZE};
  vkCmdPipelineBarrier(cb[1], VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 0, 0, 1, &bb, 0, 0);
  CK(vkEndCommandBuffer(cb[1])); si.pCommandBuffers = &cb[1];
  printf("SUBMIT copy\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull));

  uint32_t ok = 0, bad = 0;
  for (uint32_t y = 0; y < H; y++) {
    char row[W + 1]; row[W] = 0;
    for (uint32_t x = 0; x < W; x++) {
      uint32_t w = px[y * W + x], e = (x >= 8 && x < 24 && y >= 8 && y < 24) ? QUAD_WORD : CLEAR_WORD;
      row[x] = w == CLEAR_WORD ? '.' : w == QUAD_WORD ? '#' : '?';
      if (w == e) ok++; else if (bad++ < 8) printf("BAD x=%u y=%u got 0x%08x want 0x%08x\n", x, y, w, e);
    }
    printf("ROW %3u %s\n", y, row);
  }
  printf("WORDS centre 0x%08x corner 0x%08x\n", px[16 * W + 16], px[0]);
  printf("RESULT %s ok=%u bad=%u\n", bad ? "FAIL" : "PASS", ok, bad); fflush(stdout);

  if (use_pb) { // VK_KHR_pipeline_binary: never changes the exit code
    VkPipelineCreateFlags2CreateInfoKHR f2 = {VK_STRUCTURE_TYPE_PIPELINE_CREATE_FLAGS_2_CREATE_INFO_KHR, .flags = CREATE_2_CAPTURE_DATA};
    gpc.pNext = &f2; VkPipeline p2; VkResult r = vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &p2);
    PFN_CreatePB cpb = (PFN_CreatePB)vkGetDeviceProcAddr(d, "vkCreatePipelineBinariesKHR");
    PFN_GetPBData gpd = (PFN_GetPBData)vkGetDeviceProcAddr(d, "vkGetPipelineBinaryDataKHR");
    if (r || !cpb || !gpd) { printf("PBIN no pipeline %d or entry points %p %p\n", r, (void *)cpb, (void *)gpd); return bad ? 1 : 0; }
    PBCreateInfo pci = {ST_PB_CREATE_INFO, .pipeline = p2}; PBHandlesInfo hi = {.sType = ST_PB_HANDLES_INFO};
    r = cpb(d, &pci, 0, &hi); printf("PBIN count %u r=%d\n", hi.pipelineBinaryCount, r);
    if (r || !hi.pipelineBinaryCount || hi.pipelineBinaryCount > 16) return bad ? 1 : 0;
    PBHandle hs[16]; hi.pPipelineBinaries = hs; r = cpb(d, &pci, 0, &hi); if (r) { printf("PBIN create %d\n", r); return bad ? 1 : 0; }
    FILE *f = fopen(PBOUT, "wb");
    for (uint32_t i = 0; i < hi.pipelineBinaryCount && f; i++) {
      PBDataInfo di = {ST_PB_DATA_INFO, .pipelineBinary = hs[i]}; PBKey key = {.sType = ST_PB_KEY}; size_t sz = 0;
      r = gpd(d, &di, &key, &sz, 0); if (r) { printf("PBIN size %u r=%d\n", i, r); break; }
      void *buf = malloc(sz); r = gpd(d, &di, &key, &sz, buf); if (r) { printf("PBIN data %u r=%d\n", i, r); free(buf); break; }
      uint32_t hdr[2] = {key.keySize, (uint32_t)sz}; fwrite(hdr, 4, 2, f); fwrite(key.key, 1, 32, f); fwrite(buf, 1, sz, f); free(buf);
      printf("PBIN binary %u key %u bytes data %zu bytes\n", i, key.keySize, sz);
    }
    if (f) fclose(f); printf("PBIN written %s (per binary: u32 keySize, u32 dataSize, key[32], data)\n", PBOUT);
  }
  return bad ? 1 : 0;
}
