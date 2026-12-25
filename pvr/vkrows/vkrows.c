// vkrows: what does one more small pass cost the GPU, and what of it is the change of address space, the barrier, the submit? Vulkan alone, NO submit of ours, iOS off. pvr/GPU-TIME-NOTES.md, section 5.
//
//   vkrows [--second] [--look] [--capture LOOPS] [LIBVULKAN]
//
// A row: one long pass over 780x1740 (the plug), then six small passes sent while it still runs, so that all of them wait in the queue. What is measured is from the plug's end to the row's
// end, by the kernel's times of the fences (sync files); there are no timestamps in the command buffers. Rows of one pass, for some arms, tell what is not the passes'.
//   A  six passes in one submit, none reads another, no barrier       B  each reads the one before, barrier from colour output to fragment shader      C  B with a barrier from everything to everything
//   D  A as six submits                                               E  D from two VkDevices in turn (the plug's device is the second in the row)     F  B as six dispatches, barrier compute to compute
//   G  D, each submit waits for the fence of the one before (SYNC_FD, at colour output and fragment shader)      H  G from two devices in turn      Z  G, waiting at every stage
// Every arm at 8x9 and 224x112, RGBA8, usage as iDroid's (no compression). A round has every arm once; even rounds go through the list forwards, odd ones backwards. Round 0 is not counted.
// `--second`: other arms, to compare with rows of OUR jobs as `sizes` measured them, which had no plug: from the end of the first job to the end of the last. A small letter is an arm without the plug.
//   D  as above      S s  A as two submits, the first pass alone and then the five: one end to begin from, and no more of the CPU's time in between than one submit
//   T t  S with iOS's three colours, the first stored, RGBA16F and R32F in the tile alone      L l  S into 780x1740, cleared whole, the draw in its corner
// `--look` alone: only round 0 and the pictures (for a computer). `--capture LOOPS`: every arm with six passes once at 8x9, no pictures, a file that is not there is opened before each row as a mark
// for a call logger; its times say nothing. Exit: 0 done; 2 usage; 3 a call of Vulkan's failed; 4 a fence did not come within 500 ms, nothing more is sent; 5 a picture is wrong.
#define VK_NO_PROTOTYPES
#include <vulkan/vulkan.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <time.h>
#include <unistd.h>
#ifdef __ANDROID__
#include <linux/sync_file.h>
#define FD 1
#else
#define FD 0
#endif
#include "shaders.h"

#define MOST 6
#define ROUNDS 9
#define W 780
#define H 1740
#define HALF VK_FORMAT_R16G16B16A16_SFLOAT
#define REAL VK_FORMAT_R32_SFLOAT
#define CHECK(x) do { VkResult r_ = (x); if (r_ != VK_SUCCESS) { printf("FAIL %s: %d\n", #x, r_); fflush(stdout); _exit(3); } } while (0)

#define GLOBAL(X) X(vkCreateInstance)
#define INST(X) X(vkEnumeratePhysicalDevices) X(vkGetPhysicalDeviceQueueFamilyProperties) X(vkGetPhysicalDeviceMemoryProperties) X(vkGetPhysicalDeviceProperties) X(vkCreateDevice) X(vkGetDeviceProcAddr)
#define DEV(X) X(vkGetDeviceQueue) X(vkCreateImage) X(vkGetImageMemoryRequirements) X(vkAllocateMemory) X(vkBindImageMemory) X(vkCreateImageView) X(vkCreateSampler) X(vkCreateBuffer) \
  X(vkGetBufferMemoryRequirements) X(vkBindBufferMemory) X(vkMapMemory) X(vkCreateDescriptorSetLayout) X(vkCreatePipelineLayout) X(vkCreateShaderModule) X(vkCreateGraphicsPipelines) \
  X(vkCreateComputePipelines) X(vkCreateDescriptorPool) X(vkAllocateDescriptorSets) X(vkUpdateDescriptorSets) X(vkCreateCommandPool) X(vkAllocateCommandBuffers) X(vkBeginCommandBuffer) \
  X(vkEndCommandBuffer) X(vkCmdPipelineBarrier) X(vkCmdBeginRendering) X(vkCmdEndRendering) X(vkCmdBindPipeline) X(vkCmdBindDescriptorSets) X(vkCmdPushConstants) X(vkCmdSetViewport) \
  X(vkCmdSetScissor) X(vkCmdDraw) X(vkCmdDispatch) X(vkCmdClearColorImage) X(vkCmdCopyImageToBuffer) X(vkCreateFence) X(vkResetFences) X(vkWaitForFences) X(vkCreateSemaphore) \
  X(vkQueueSubmit) X(vkDeviceWaitIdle)
#define FDS(X) X(vkGetFenceFdKHR) X(vkImportSemaphoreFdKHR)
#define P(f) static PFN_##f f;
GLOBAL(P) INST(P)
#define M(f) PFN_##f f;
typedef struct { VkImage i; VkImageView v; } Img;
typedef struct {
  VkDevice d; DEV(M) FDS(M)
  VkQueue q; VkCommandPool pool; VkSampler sampler; VkDescriptorSetLayout sl; VkPipelineLayout pl; VkPipeline gfx, gfx3, comp, plug; VkDescriptorPool dp;
  Img src[2], t[2][MOST], big, wide[MOST], half[2][MOST], real[2][MOST];
  VkDescriptorSet set[2][MOST][2]; // [size][pass][reads the one before]
  VkBuffer back; uint8_t *seen;
  VkFence fence[MOST + 1]; VkSemaphore sem[MOST];
} Dev;
static Dev D[2];
static VkPhysicalDeviceMemoryProperties mem;
static uint32_t family;
static const uint32_t S[2][2] = {{8, 9}, {224, 112}};
static const float BASE[4] = {40 / 255.f, 80 / 255.f, 120 / 255.f, 1};
static int devices = 2, second;

typedef struct { char arm; int size, n; VkCommandBuffer c[MOST]; int submits; } Row;
static int up(char a) { return a >= 'a' ? a - 32 : a; }
static int two(char a) { return a == 'E' || a == 'H'; }
static int chain(char a) { return a == 'B' || a == 'C' || a == 'F'; }
static int waits(char a) { return a == 'G' || a == 'H' || a == 'Z'; }
static int split(char a) { a = (char)up(a); return a == 'S' || a == 'T' || a == 'L'; }
static int one(char a) { return a == 'A' || a == 'B' || a == 'C' || a == 'F'; }
static int dev_of(char a, int k) { return two(a) ? (k + 1) % 2 : 0; } // the plug's device is 0

static int submit_of(char a, int k) { return one(a) ? 0 : split(a) ? k > 0 : k; }

static int64_t now_ns(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000000ll + t.tv_nsec; }
static int mhz(void) {
  char b[32] = {0}; int f = open("/sys/class/devfreq/34f00000.gpu0/cur_freq", O_RDONLY); if (f < 0) return 0;
  ssize_t n = read(f, b, sizeof b - 1); close(f); return n > 0 ? (int)(atoll(b) / 1000000) : 0;
}
static uint32_t kind(uint32_t bits, VkMemoryPropertyFlags f) {
  for (uint32_t i = 0; i < mem.memoryTypeCount; i++) if (bits >> i & 1 && (mem.memoryTypes[i].propertyFlags & f) == f) return i;
  printf("FAIL no memory type of %x with %x\n", bits, f); _exit(3);
}
static const VkImageSubresourceRange COL = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1};

// `format` 0: a picture to store and read; else one that lives in the tile alone.
static Img image(Dev *d, uint32_t w, uint32_t h, VkFormat format) {
  Img r; VkImageCreateInfo i = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = VK_FORMAT_R8G8B8A8_UNORM, .extent = {w, h, 1}, .mipLevels = 1, .arrayLayers = 1, .samples = 1,
    .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_STORAGE_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT};
  if (format) { i.format = format; i.usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT; }
  CHECK(d->vkCreateImage(d->d, &i, 0, &r.i)); VkMemoryRequirements q; d->vkGetImageMemoryRequirements(d->d, r.i, &q);
  VkMemoryPropertyFlags f = VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT;
  if (format) for (uint32_t k = 0; k < mem.memoryTypeCount; k++) if (q.memoryTypeBits >> k & 1 && mem.memoryTypes[k].propertyFlags & VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT) f = VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT;
  VkMemoryAllocateInfo a = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = q.size, .memoryTypeIndex = kind(q.memoryTypeBits, f)}; VkDeviceMemory m;
  CHECK(d->vkAllocateMemory(d->d, &a, 0, &m)); CHECK(d->vkBindImageMemory(d->d, r.i, m, 0));
  VkImageViewCreateInfo v = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = r.i, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = i.format, .subresourceRange = COL};
  CHECK(d->vkCreateImageView(d->d, &v, 0, &r.v)); return r;
}
static VkPipeline pipeline(Dev *d, const uint32_t *fs, size_t n, uint32_t colours) {
  VkShaderModule m[2]; VkShaderModuleCreateInfo a = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = sizeof row_vert, .pCode = row_vert}, b = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = n, .pCode = fs};
  CHECK(d->vkCreateShaderModule(d->d, &a, 0, m)); CHECK(d->vkCreateShaderModule(d->d, &b, 0, m + 1));
  VkPipelineShaderStageCreateInfo s[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = m[0], .pName = "main"},
    {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .module = m[1], .pName = "main"}};
  VkPipelineVertexInputStateCreateInfo vi = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO};
  VkPipelineInputAssemblyStateCreateInfo ia = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
  VkPipelineViewportStateCreateInfo vp = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .scissorCount = 1};
  VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .lineWidth = 1};
  VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = 1};
  VkPipelineColorBlendAttachmentState ba[3] = {{.colorWriteMask = 15}, {.colorWriteMask = 15}, {.colorWriteMask = 15}}; VkPipelineColorBlendStateCreateInfo cb = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = colours, .pAttachments = ba};
  VkDynamicState dy[2] = {VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR}; VkPipelineDynamicStateCreateInfo ds = {VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, .dynamicStateCount = 2, .pDynamicStates = dy};
  VkFormat f[3] = {VK_FORMAT_R8G8B8A8_UNORM, HALF, REAL}; VkPipelineRenderingCreateInfo ri = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = colours, .pColorAttachmentFormats = f};
  VkGraphicsPipelineCreateInfo g = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .pNext = &ri, .stageCount = 2, .pStages = s, .pVertexInputState = &vi, .pInputAssemblyState = &ia, .pViewportState = &vp,
    .pRasterizationState = &rs, .pMultisampleState = &ms, .pColorBlendState = &cb, .pDynamicState = &ds, .layout = d->pl};
  VkPipeline p; CHECK(d->vkCreateGraphicsPipelines(d->d, 0, 1, &g, 0, &p)); return p;
}
static VkCommandBuffer begin(Dev *d) {
  VkCommandBuffer c; VkCommandBufferAllocateInfo a = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = d->pool, .level = VK_COMMAND_BUFFER_LEVEL_PRIMARY, .commandBufferCount = 1};
  CHECK(d->vkAllocateCommandBuffers(d->d, &a, &c)); VkCommandBufferBeginInfo b = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; CHECK(d->vkBeginCommandBuffer(c, &b)); return c;
}
static void wall(Dev *d, VkCommandBuffer c, VkPipelineStageFlags a, VkAccessFlags wa, VkPipelineStageFlags b, VkAccessFlags wb) {
  VkMemoryBarrier m = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = wa, .dstAccessMask = wb}; d->vkCmdPipelineBarrier(c, a, b, 0, 1, &m, 0, 0, 0, 0);
}
static void all(Dev *d, VkCommandBuffer c) { wall(d, c, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_ACCESS_MEMORY_WRITE_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT); }
// Into `to`, cleared over `whole`; the draw covers w x h of it. `half` and `real`: two more colours, not stored.
static void draw(Dev *d, VkCommandBuffer c, Img *to, VkExtent2D whole, uint32_t w, uint32_t h, Img *half, Img *real, VkPipeline p, VkDescriptorSet s, const void *push, uint32_t bytes) {
  VkRenderingAttachmentInfo a[3]; for (int k = 0; k < 3; k++) a[k] = (VkRenderingAttachmentInfo){VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = to->v, .imageLayout = VK_IMAGE_LAYOUT_GENERAL,
    .loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR, .storeOp = k ? VK_ATTACHMENT_STORE_OP_DONT_CARE : VK_ATTACHMENT_STORE_OP_STORE};
  if (half) { a[1].imageView = half->v; a[2].imageView = real->v; }
  VkRenderingInfo r = {VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = {{0, 0}, whole}, .layerCount = 1, .colorAttachmentCount = half ? 3 : 1, .pColorAttachments = a};
  d->vkCmdBeginRendering(c, &r); d->vkCmdBindPipeline(c, VK_PIPELINE_BIND_POINT_GRAPHICS, p);
  if (s) d->vkCmdBindDescriptorSets(c, VK_PIPELINE_BIND_POINT_GRAPHICS, d->pl, 0, 1, &s, 0, 0);
  d->vkCmdPushConstants(c, d->pl, VK_SHADER_STAGE_FRAGMENT_BIT | VK_SHADER_STAGE_COMPUTE_BIT, 0, bytes, push);
  VkViewport v = {0, 0, (float)w, (float)h, 0, 1}; d->vkCmdSetViewport(c, 0, 1, &v); VkRect2D cut = {{0, 0}, {w, h}}; d->vkCmdSetScissor(c, 0, 1, &cut); d->vkCmdDraw(c, 6, 1, 0, 0); d->vkCmdEndRendering(c);
}

static void device(VkPhysicalDevice ph, Dev *d) {
  float one1 = 1; VkDeviceQueueCreateInfo q = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = family, .queueCount = 1, .pQueuePriorities = &one1};
  const char *ext[] = {"VK_KHR_external_fence_fd", "VK_KHR_external_semaphore_fd"};
  VkPhysicalDeviceDynamicRenderingFeatures dr = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES, .dynamicRendering = VK_TRUE};
  VkDeviceCreateInfo i = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &dr, .queueCreateInfoCount = 1, .pQueueCreateInfos = &q, .enabledExtensionCount = FD ? 2 : 0, .ppEnabledExtensionNames = ext};
  CHECK(vkCreateDevice(ph, &i, 0, &d->d));
#define G1(f) d->f = (PFN_##f)vkGetDeviceProcAddr(d->d, #f); if (!d->f) { printf("FAIL no %s\n", #f); _exit(3); }
  DEV(G1)
#if FD
  FDS(G1)
#endif
  d->vkGetDeviceQueue(d->d, family, 0, &d->q);
  VkCommandPoolCreateInfo pi = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .queueFamilyIndex = family}; CHECK(d->vkCreateCommandPool(d->d, &pi, 0, &d->pool));
  VkSamplerCreateInfo si = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = VK_FILTER_LINEAR, .minFilter = VK_FILTER_LINEAR, .addressModeU = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
    .addressModeV = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .addressModeW = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE}; CHECK(d->vkCreateSampler(d->d, &si, 0, &d->sampler));
  VkShaderStageFlags fc = VK_SHADER_STAGE_FRAGMENT_BIT | VK_SHADER_STAGE_COMPUTE_BIT;
  VkDescriptorSetLayoutBinding b[2] = {{0, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, fc, 0}, {1, VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, 1, VK_SHADER_STAGE_COMPUTE_BIT, 0}};
  VkDescriptorSetLayoutCreateInfo li = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 2, .pBindings = b}; CHECK(d->vkCreateDescriptorSetLayout(d->d, &li, 0, &d->sl));
  VkPushConstantRange pr = {fc, 0, 8}; VkPipelineLayoutCreateInfo pl = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &d->sl, .pushConstantRangeCount = 1, .pPushConstantRanges = &pr};
  CHECK(d->vkCreatePipelineLayout(d->d, &pl, 0, &d->pl)); d->gfx = pipeline(d, row_frag, sizeof row_frag, 1); d->plug = pipeline(d, plug_frag, sizeof plug_frag, 1); if (second) d->gfx3 = pipeline(d, row3_frag, sizeof row3_frag, 3);
  VkShaderModuleCreateInfo cm = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = sizeof row_comp, .pCode = row_comp}; VkShaderModule m; CHECK(d->vkCreateShaderModule(d->d, &cm, 0, &m));
  VkComputePipelineCreateInfo cp = {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO, .stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = m, .pName = "main"}, .layout = d->pl};
  CHECK(d->vkCreateComputePipelines(d->d, 0, 1, &cp, 0, &d->comp));
  VkDescriptorPoolSize ps[2] = {{VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 4 * MOST}, {VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, 4 * MOST}};
  VkDescriptorPoolCreateInfo dp = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 4 * MOST, .poolSizeCount = 2, .pPoolSizes = ps}; CHECK(d->vkCreateDescriptorPool(d->d, &dp, 0, &d->dp));
  d->big = image(d, W, H, 0);
  if (second) { for (int k = 0; k < MOST; k++) d->wide[k] = image(d, W, H, 0); for (int s = 0; s < 2; s++) { for (int k = 0; k < MOST; k++) { d->half[s][k] = image(d, S[s][0], S[s][1], HALF); d->real[s][k] = image(d, S[s][0], S[s][1], REAL); } } }
  for (int s = 0; s < 2; s++) { d->src[s] = image(d, S[s][0], S[s][1], 0); for (int k = 0; k < MOST; k++) d->t[s][k] = image(d, S[s][0], S[s][1], 0); }
  for (int s = 0; s < 2; s++) for (int k = 0; k < MOST; k++) for (int p = 0; p < 2; p++) {
    VkDescriptorSetAllocateInfo a = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = d->dp, .descriptorSetCount = 1, .pSetLayouts = &d->sl}; CHECK(d->vkAllocateDescriptorSets(d->d, &a, &d->set[s][k][p]));
    VkDescriptorImageInfo r = {d->sampler, p && k ? d->t[s][k - 1].v : d->src[s].v, VK_IMAGE_LAYOUT_GENERAL}, w = {0, d->t[s][k].v, VK_IMAGE_LAYOUT_GENERAL};
    VkWriteDescriptorSet u[2] = {{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = d->set[s][k][p], .dstBinding = 0, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, .pImageInfo = &r},
      {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = d->set[s][k][p], .dstBinding = 1, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, .pImageInfo = &w}};
    d->vkUpdateDescriptorSets(d->d, 2, u, 0, 0); }
  VkBufferCreateInfo bi = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = MOST * 224 * 112 * 4, .usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT}; CHECK(d->vkCreateBuffer(d->d, &bi, 0, &d->back));
  VkMemoryRequirements rq; d->vkGetBufferMemoryRequirements(d->d, d->back, &rq); VkDeviceMemory bm;
  VkMemoryAllocateInfo ba = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = rq.size, .memoryTypeIndex = kind(rq.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT)};
  CHECK(d->vkAllocateMemory(d->d, &ba, 0, &bm)); CHECK(d->vkBindBufferMemory(d->d, d->back, bm, 0)); CHECK(d->vkMapMemory(d->d, bm, 0, VK_WHOLE_SIZE, 0, (void **)&d->seen));
  VkExportFenceCreateInfo ef = {VK_STRUCTURE_TYPE_EXPORT_FENCE_CREATE_INFO, .handleTypes = VK_EXTERNAL_FENCE_HANDLE_TYPE_SYNC_FD_BIT}; VkFenceCreateInfo fi = {VK_STRUCTURE_TYPE_FENCE_CREATE_INFO, .pNext = FD ? &ef : 0};
  for (int k = 0; k <= MOST; k++) CHECK(d->vkCreateFence(d->d, &fi, 0, &d->fence[k]));
  VkSemaphoreCreateInfo se = {VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO}; for (int k = 0; k < MOST; k++) CHECK(d->vkCreateSemaphore(d->d, &se, 0, &d->sem[k]));
}

// The sync file of a submit's end, -1 if it was over by then or there are none here.
static int file_of(Dev *d, int slot) {
  int fd = -1;
#if FD
  VkFenceGetFdInfoKHR g = {VK_STRUCTURE_TYPE_FENCE_GET_FD_INFO_KHR, .fence = d->fence[slot], .handleType = VK_EXTERNAL_FENCE_HANDLE_TYPE_SYNC_FD_BIT}; CHECK(d->vkGetFenceFdKHR(d->d, &g, &fd));
#else
  (void)d; (void)slot;
#endif
  return fd;
}
// Sends one command buffer; behind the sync file `after` if that is not -1 (it is taken).
static void send0(Dev *d, VkCommandBuffer c, int slot, int after, VkPipelineStageFlags at) {
  VkSubmitInfo s = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &c};
#if FD
  if (after >= 0) {
    VkImportSemaphoreFdInfoKHR i = {VK_STRUCTURE_TYPE_IMPORT_SEMAPHORE_FD_INFO_KHR, .semaphore = d->sem[slot], .flags = VK_SEMAPHORE_IMPORT_TEMPORARY_BIT, .handleType = VK_EXTERNAL_SEMAPHORE_HANDLE_TYPE_SYNC_FD_BIT, .fd = after};
    CHECK(d->vkImportSemaphoreFdKHR(d->d, &i)); s.waitSemaphoreCount = 1; s.pWaitSemaphores = &d->sem[slot]; s.pWaitDstStageMask = &at; }
#else
  (void)after; (void)at;
#endif
  CHECK(d->vkResetFences(d->d, 1, &d->fence[slot])); CHECK(d->vkQueueSubmit(d->q, 1, &s, d->fence[slot]));
}
static int send1(Dev *d, VkCommandBuffer c, int slot, int after, VkPipelineStageFlags at) { send0(d, c, slot, after, at); return file_of(d, slot); }
// When it was over, by the kernel (without sync files: when this thread saw it); 0: not known.
static int64_t ended(Dev *d, int slot, int fd) {
#if FD
  (void)d; (void)slot; if (fd < 0) return 0;
  struct pollfd p = {fd, POLLIN, 0}; if (poll(&p, 1, 500) != 1) { printf("HANG: a fence did not come within 500 ms; nothing more is sent\n"); fflush(stdout); _exit(4); }
  struct sync_fence_info f[8]; memset(f, 0, sizeof f); struct sync_file_info i; memset(&i, 0, sizeof i); i.num_fences = 8; i.sync_fence_info = (uintptr_t)f; int64_t t = 0;
  if (ioctl(fd, SYNC_IOC_FILE_INFO, &i) || i.status != 1) { printf("FAIL a sync file's status is %d\n", i.status); fflush(stdout); _exit(3); }
  for (uint32_t k = 0; k < i.num_fences && k < 8; k++) if ((int64_t)f[k].timestamp_ns > t) t = (int64_t)f[k].timestamp_ns;
  close(fd); return t;
#else
  (void)fd; CHECK(d->vkWaitForFences(d->d, 1, &d->fence[slot], VK_TRUE, 60000000000ull)); return now_ns();
#endif
}

static void record(Row *r) {
  const uint32_t *z = S[r->size]; float push[2] = {(float)z[0], (float)z[1]}; r->submits = one(r->arm) ? 1 : split(r->arm) ? 2 : r->n; VkCommandBuffer c = 0;
  const VkPipelineStageFlags out = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, fs = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, cs = VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT;
  for (int k = 0; k < r->n; k++) {
    Dev *d = &D[dev_of(r->arm, k)];
    const int in = submit_of(r->arm, k);
    if (!k || in != submit_of(r->arm, k - 1)) c = begin(d);
    // The first of a row comes behind the plug, in every arm the same way.
    if (!k) wall(d, c, out, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, fs | cs | out, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT);
    else if (r->arm == 'B') wall(d, c, out, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, fs, VK_ACCESS_SHADER_READ_BIT);
    else if (r->arm == 'C') all(d, c);
    else if (r->arm == 'F') wall(d, c, cs, VK_ACCESS_SHADER_WRITE_BIT, cs, VK_ACCESS_SHADER_READ_BIT);
    VkDescriptorSet s = d->set[r->size][k][chain(r->arm)];
    if (r->arm == 'F') {
      d->vkCmdBindPipeline(c, VK_PIPELINE_BIND_POINT_COMPUTE, d->comp); d->vkCmdBindDescriptorSets(c, VK_PIPELINE_BIND_POINT_COMPUTE, d->pl, 0, 1, &s, 0, 0);
      d->vkCmdPushConstants(c, d->pl, VK_SHADER_STAGE_FRAGMENT_BIT | VK_SHADER_STAGE_COMPUTE_BIT, 0, 8, push); d->vkCmdDispatch(c, (z[0] + 7) / 8, (z[1] + 7) / 8, 1);
    } else {
      int wide = up(r->arm) == 'L', three = up(r->arm) == 'T'; VkExtent2D whole = wide ? (VkExtent2D){W, H} : (VkExtent2D){z[0], z[1]};
      draw(d, c, wide ? &d->wide[k] : &d->t[r->size][k], whole, z[0], z[1], three ? &d->half[r->size][k] : 0, three ? &d->real[r->size][k] : 0, three ? d->gfx3 : d->gfx, s, push, 8); }
    if (k == r->n - 1 || in != submit_of(r->arm, k + 1)) { CHECK(d->vkEndCommandBuffer(c)); r->c[in] = c; }
  }
}

static VkCommandBuffer plug_of(int loops) {
  Dev *d = &D[0]; VkCommandBuffer c = begin(d); all(d, c); int p[2] = {loops, 0}; draw(d, c, &d->big, (VkExtent2D){W, H}, W, H, 0, 0, d->plug, 0, p, 8); CHECK(d->vkEndCommandBuffer(c)); return c;
}

static void row(Row *r, VkCommandBuffer plug, int loops, int round, int mark) {
  if (mark) { char p[64]; snprintf(p, sizeof p, "/dev/row_%c_%ux%u_%d", r->arm, S[r->size][0], S[r->size][1], r->n); int f = open(p, O_RDONLY); if (f >= 0) close(f); }
  int fd[MOST + 1]; int before = mhz(); int64_t t0 = now_ns(), e[MOST + 1]; const VkPipelineStageFlags some = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT | VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT;
  const int bare = r->arm >= 'a'; fd[0] = bare ? -1 : send1(&D[0], plug, MOST, -1, 0);
  // Two submits: nothing in between, for from an idle GPU the first pass is over soon. Their files are fetched after both.
  if (split(r->arm)) for (int k = 0; k < r->submits; k++) send0(&D[0], r->c[k], k, -1, 0);
  else for (int k = 0; k < r->submits; k++) {
    int w = -1;
    if (waits(r->arm)) {
#if FD
      w = fd[k] >= 0 ? dup(fd[k]) : -1;
#else
      if (k) ended(&D[dev_of(r->arm, k - 1)], k - 1, -1); // no such files here: this thread waits
#endif
    }
    fd[k + 1] = send1(&D[dev_of(r->arm, k)], r->c[k], k, w, r->arm == 'Z' ? VK_PIPELINE_STAGE_ALL_COMMANDS_BIT : some); }
  int64_t sent = now_ns(); if (split(r->arm)) for (int k = 0; k < r->submits; k++) fd[k + 1] = file_of(&D[0], k);
  e[0] = bare ? t0 : ended(&D[0], MOST, fd[0]); for (int k = 0; k < r->submits; k++) e[k + 1] = ended(&D[dev_of(r->arm, k)], k, fd[k + 1]);
  int after = mhz();
  printf("row: round %d arm %c size %ux%u n %d loops %d mhz %d %d sent %lld plug %lld ends", round, r->arm, S[r->size][0], S[r->size][1], r->n, loops, before, after, (long long)(sent - t0) / 1000, e[0] ? (long long)(e[0] - t0) / 1000 : -1ll);
  for (int k = 0; k < r->submits; k++) printf(" %lld", e[k + 1] ? (long long)(e[k + 1] - t0) / 1000 : -1ll);
  printf("\n"); fflush(stdout); usleep(3000);
}

// Copies the targets of a row for the CPU and clears them: a target that a later row left alone is black, not right.
static int look(Row *r) {
  int bad = 0; const uint32_t w = S[r->size][0], h = S[r->size][1];
  for (int g = 0; g < devices; g++) {
    Dev *d = &D[g]; VkCommandBuffer c = 0; VkClearColorValue zero = {{0, 0, 0, 0}};
    for (int k = 0; k < r->n; k++) if (dev_of(r->arm, k) == g) {
      if (!c) { c = begin(d); all(d, c); }
      VkBufferImageCopy b = {.bufferOffset = (VkDeviceSize)k * w * h * 4, .imageSubresource = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, .imageExtent = {w, h, 1}};
      VkImage im = up(r->arm) == 'L' ? d->wide[k].i : d->t[r->size][k].i; d->vkCmdCopyImageToBuffer(c, im, VK_IMAGE_LAYOUT_GENERAL, d->back, 1, &b); all(d, c); d->vkCmdClearColorImage(c, im, VK_IMAGE_LAYOUT_GENERAL, &zero, 1, &COL); }
    if (!c) continue;
    wall(d, c, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_ACCESS_MEMORY_WRITE_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT | VK_PIPELINE_STAGE_HOST_BIT, VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT | VK_ACCESS_HOST_READ_BIT);
    CHECK(d->vkEndCommandBuffer(c)); ended(d, 0, send1(d, c, 0, -1, 0));
    // The file may have been over at once; the device is idle either way before the CPU looks.
    CHECK(d->vkDeviceWaitIdle(d->d));
    for (int k = 0; k < r->n; k++) if (dev_of(r->arm, k) == g) {
      const uint8_t *p = d->seen + (size_t)k * w * h * 4; int up = chain(r->arm) ? k + 1 : 1; uint8_t want[4] = {(uint8_t)(40 + up), (uint8_t)(80 + up), (uint8_t)(120 + up), 255}; uint32_t no = 0;
      for (uint32_t i = 0; i < w * h; i++) no += memcmp(p + 4 * i, want, 4) != 0;
      if (no) { bad++; printf("picture: arm %c %ux%u pass %d of %d: %u of %u pixels wrong, first %02x%02x%02x%02x\n", r->arm, w, h, k + 1, r->n, no, w * h, p[0], p[1], p[2], p[3]); } }
  }
  if (!bad) printf("picture: arm %c %ux%u, %d passes: right\n", r->arm, w, h, r->n);
  fflush(stdout); return bad;
}

int main(int argc, char **argv) {
  const char *lib = "libvulkan.so"; int only = 0, capture = 0;
  for (int i = 1; i < argc; i++) {
    if (!strcmp(argv[i], "--look")) only = 1;
    else if (!strcmp(argv[i], "--second")) second = 1;
    else if (!strcmp(argv[i], "--capture") && i + 1 < argc && atoi(argv[i + 1]) > 0) capture = atoi(argv[++i]);
    else if (argv[i][0] != '-') lib = argv[i];
    else { printf("usage: vkrows [--second] [--look] [--capture LOOPS] [LIBVULKAN]\n"); return 2; } }
  void *so = dlopen(lib, RTLD_NOW); if (!so) { printf("FAIL %s\n", dlerror()); return 3; }
  PFN_vkGetInstanceProcAddr get = (PFN_vkGetInstanceProcAddr)dlsym(so, "vkGetInstanceProcAddr"); if (!get) get = (PFN_vkGetInstanceProcAddr)dlsym(so, "vk_icdGetInstanceProcAddr"); if (!get) { printf("FAIL no vkGetInstanceProcAddr\n"); return 3; }
#define G0(f) f = (PFN_##f)get(NULL, #f); if (!f) { printf("FAIL no %s\n", #f); return 3; }
  GLOBAL(G0)
  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3}; VkInstanceCreateInfo ii = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai}; VkInstance in;
  CHECK(vkCreateInstance(&ii, 0, &in));
#define G2(f) f = (PFN_##f)get(in, #f); if (!f) { printf("FAIL no %s\n", #f); return 3; }
  INST(G2)
  uint32_t n = 1; VkPhysicalDevice ph; VkResult pr = vkEnumeratePhysicalDevices(in, &n, &ph); if ((pr != VK_SUCCESS && pr != VK_INCOMPLETE) || !n) { printf("FAIL no device\n"); return 3; }
  VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(ph, &pp); vkGetPhysicalDeviceMemoryProperties(ph, &mem);
  VkQueueFamilyProperties qf[8]; n = 8; vkGetPhysicalDeviceQueueFamilyProperties(ph, &n, qf);
  for (family = 0; family < n; family++) if ((qf[family].queueFlags & (VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_COMPUTE_BIT)) == (VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_COMPUTE_BIT)) break;
  if (family == n) { printf("FAIL no queue\n"); return 3; }
  printf("device: %s, driver %x, sync files %d\n", pp.deviceName, pp.driverVersion, FD);
  for (int g = 0; g < devices; g++) { if (capture) { char p[32]; snprintf(p, sizeof p, "/dev/row_device_%d", g); int f = open(p, O_RDONLY); if (f >= 0) close(f); } device(ph, &D[g]); }
  // Every image into the general layout, for good; the sources get their colour.
  for (int g = 0; g < devices; g++) {
    Dev *d = &D[g]; VkCommandBuffer c = begin(d); VkImageMemoryBarrier b[8 * (MOST + 1)]; int k = 0; VkClearColorValue col; memcpy(col.float32, BASE, sizeof BASE);
#define TO(x) b[k++] = (VkImageMemoryBarrier){VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .dstAccessMask = VK_ACCESS_MEMORY_WRITE_BIT, .oldLayout = VK_IMAGE_LAYOUT_UNDEFINED, .newLayout = VK_IMAGE_LAYOUT_GENERAL, \
      .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = (x).i, .subresourceRange = COL}
    if (second) { for (int j = 0; j < MOST; j++) TO(d->wide[j]); for (int s = 0; s < 2; s++) for (int j = 0; j < MOST; j++) { TO(d->half[s][j]); TO(d->real[s][j]); } }
    TO(d->big); for (int s = 0; s < 2; s++) { TO(d->src[s]); for (int j = 0; j < MOST; j++) TO(d->t[s][j]); }
    d->vkCmdPipelineBarrier(c, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 0, 0, 0, 0, (uint32_t)k, b);
    for (int s = 0; s < 2; s++) d->vkCmdClearColorImage(c, d->src[s].i, VK_IMAGE_LAYOUT_GENERAL, &col, 1, &COL);
    all(d, c); CHECK(d->vkEndCommandBuffer(c)); ended(d, 0, send1(d, c, 0, -1, 0)); CHECK(d->vkDeviceWaitIdle(d->d)); }

  static const struct { char a; int n; } LIST[] = {{'A', 6}, {'B', 6}, {'C', 6}, {'D', 6}, {'E', 6}, {'F', 6}, {'G', 6}, {'H', 6}, {'Z', 6}, {'A', 1}, {'E', 1}, {'F', 1}, {'G', 1}},
    AGAIN[] = {{'D', 6}, {'S', 6}, {'s', 6}, {'T', 6}, {'t', 6}, {'L', 6}, {'l', 6}};
  enum { N = sizeof LIST / sizeof *LIST, N2 = sizeof AGAIN / sizeof *AGAIN }; static Row rows[2 * N]; int m = 0;
  for (int k = 0; k < (second ? N2 : N); k++) for (int s = 0; s < 2; s++) {
    const char a = second ? AGAIN[k].a : LIST[k].a; const int n6 = second ? AGAIN[k].n : LIST[k].n;
    if ((capture && (s || n6 == 1)) || (up(a) == 'L' && s)) continue;
    rows[m] = (Row){.arm = a, .size = s, .n = n6}; record(&rows[m++]); }

  // The plug: 3 ms and more, so that a row is sent while it runs. It starts short and doubles; one over 10 ms is not used. From the submit's RETURN to its end, and the second of two in a row: the call itself
  // takes milliseconds where the GPU slept.
  int loops = capture ? capture : 4; VkCommandBuffer plug = plug_of(loops);
  if (!capture && !only) for (int last = 0;; loops *= 2) {
    plug = plug_of(loops); int c0 = mhz(), us = 0;
    for (int twice = 0; twice < 2; twice++) { int fd = send1(&D[0], plug, MOST, -1, 0); int64_t t = now_ns(), e = ended(&D[0], MOST, fd); us = e ? (int)((e - t) / 1000) : 0; }
    printf("plug: %d loops: %d us from the submit's return, %d MHz\n", loops, us, c0); fflush(stdout);
    if (us > 10000) { if (!last) { printf("FAIL no plug between 3 and 10 ms\n"); return 3; } loops = last; plug = plug_of(loops); break; }
    if (us >= 3000) break;
    if (loops >= 4096) { printf("FAIL the plug stays short\n"); return 3; }
    last = loops; usleep(3000); }
  int bad = 0; const int rounds = capture || only ? 1 : ROUNDS;
  for (int r = 0; r < rounds; r++) {
    for (int k = 0; k < m; k++) { Row *x = &rows[r % 2 ? m - 1 - k : k]; row(x, plug, loops, r, capture); if (!capture && (r == 0 || r == rounds - 1)) bad += look(x); }
    if (bad) { printf("RESULT WRONG: %d pictures\n", bad); fflush(stdout); _exit(5); } }
  printf("RESULT DONE: %d rounds of %d rows, %d MHz at the end\n", rounds, m, mhz()); fflush(stdout);
  _exit(0); // nothing is destroyed: the process ends
}
