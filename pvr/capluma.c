// capluma: what the two compute kernels of iOS's UI need (compute_average_luma, compute_sum_luma: groups of 32x32 threads, 2x1 of them, 16 KiB of
// threadgroup memory, one picture read; then one group of one thread with 16 bytes that reads the first one's result). Our own GLSL kernels
// (tools/gencapluma.py) through the VENDOR's Vulkan driver, no iOS code. Capture with vadump_gfx.so or fulllog_gfx.so at KickCDM (129.8).
// Built as captri: aarch64-linux-android33-clang -O2 -s -Wall -Wextra -Werror -lvulkan.
//   captri dir=D l=X,Y,Z g=X,Y,Z [sh=WORDS] [n=1..3] [bar=1] [tex=1|2 t=W,H] [two=1]
//   l, g   threads a group and groups; D/tri.comp.spv was made for them. At most 4096 threads in all.
//   sh     words of threadgroup memory: each thread writes one, waits, and reads its neighbour's
//   n      the dispatch that many times in one command buffer, all alike (they write the same words); bar=1: a compute-to-compute barrier between them
//   tex    a BGRA8 picture read at the thread's place: 1 in rows (host memory), 2 the driver's own layout (filled by a copy, a submit of its own before)
//   two    after a barrier, D/tri2.comp.spv: one group of one thread, 16 bytes of threadgroup memory, word 4096 = the sum of words 0 to 63
// Expected, worked out here: word i of the threads = 3i + 1 [+ 5j + 7 of the neighbour j] [+ the texel], every other word unchanged. Prints RESULT.
#include <vulkan/vulkan.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define NW 8192u
#define SUM 4096u
static const char *DIR = ".";
static uint32_t L[3] = {1, 1, 1}, G[3] = {1, 1, 1}, T[2] = {64, 32}, SH, N = 1, BAR, TEX, TWO;
static VkPhysicalDevice pd; static VkDevice d;
static uint32_t seed(uint32_t i) { i = (i + 1) * 0x9E3779B1u; i ^= i >> 15; i *= 0x85EBCA77u; return i ^ i >> 13; }
static void texel(uint32_t x, uint32_t y, uint8_t *b) { b[0] = (uint8_t)(3 * x + 1); b[1] = (uint8_t)(5 * y + 2); b[2] = (uint8_t)(x ^ y); b[3] = 255; } // B G R A
static int memtype(uint32_t bits, VkMemoryPropertyFlags want) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return (int)i;
  return -1;
}
static int nums(const char *e, uint32_t *v, int n) { for (int i = 0; i < n; i++) { char *q; v[i] = strtoul(e, &q, 0); if (q == e || *q != (i + 1 < n ? ',' : 0)) return 1; e = q + 1; } return 0; }
static int buffer(VkDeviceSize size, VkBufferUsageFlags use, VkBuffer *b, void **p) {
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = use}; CK(vkCreateBuffer(d, &bc, 0, b));
  VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, *b, &mr); int mt = memtype(mr.memoryTypeBits, 6); if (mt < 0) { printf("FAIL no host memory\n"); return 1; }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
  VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, *b, m, 0)); CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, p)); return 0;
}
static int pipeline(const char *name, VkPipelineLayout la, VkPipeline *pi) {
  char fn[512]; snprintf(fn, sizeof fn, "%s/%s", DIR, name); static uint32_t code[65536]; FILE *f = fopen(fn, "rb");
  if (!f) { printf("FAIL no %s\n", fn); return 1; } size_t cs = fread(code, 1, sizeof code, f); fclose(f);
  VkShaderModuleCreateInfo sc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = cs, .pCode = code}; VkShaderModule sm; CK(vkCreateShaderModule(d, &sc, 0, &sm));
  VkComputePipelineCreateInfo cc = {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,
    .stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = sm, .pName = "main"}, .layout = la};
  CK(vkCreateComputePipelines(d, 0, 1, &cc, 0, pi)); return 0;
}
static int submit(VkQueue q, VkCommandBuffer cb) {
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe; CK(vkCreateFence(d, &fci, 0, &fe));
  VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb};
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); return 0;
}
static void mem(VkCommandBuffer cb, VkPipelineStageFlags to, VkAccessFlags read) {
  VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_SHADER_WRITE_BIT, .dstAccessMask = read};
  vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, to, 0, 1, &mb, 0, 0, 0, 0);
}
static void layout(VkCommandBuffer cb, VkImage im, VkImageLayout from, VkImageLayout to, VkAccessFlags sa, VkAccessFlags da, VkPipelineStageFlags ss, VkPipelineStageFlags ds) {
  VkImageMemoryBarrier b = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = sa, .dstAccessMask = da, .oldLayout = from, .newLayout = to,
    .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = im, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
  vkCmdPipelineBarrier(cb, ss, ds, 0, 0, 0, 0, 0, 1, &b);
}

int main(int argc, char **argv) {
  int bad = 0;
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='); if (!e) { printf("usage: see capluma.c\n"); return 2; } *e++ = 0; const char *o = argv[i];
    if (!strcmp(o, "dir")) DIR = e; else if (!strcmp(o, "l")) bad |= nums(e, L, 3); else if (!strcmp(o, "g")) bad |= nums(e, G, 3); else if (!strcmp(o, "t")) bad |= nums(e, T, 2);
    else if (!strcmp(o, "sh")) bad |= nums(e, &SH, 1); else if (!strcmp(o, "n")) bad |= nums(e, &N, 1); else if (!strcmp(o, "bar")) bad |= nums(e, &BAR, 1);
    else if (!strcmp(o, "tex")) bad |= nums(e, &TEX, 1); else if (!strcmp(o, "two")) bad |= nums(e, &TWO, 1);
    else { printf("unknown option %s\n", o); return 2; }
  }
  uint32_t tg = L[0] * L[1] * L[2], nt = tg * G[0] * G[1] * G[2];
  if (bad || !nt || nt > SUM || tg > 1024 || N < 1 || N > 3 || BAR > 1 || TEX > 2 || TWO > 1 || (SH && SH % tg) || !T[0] || !T[1] || T[0] > 1024 || T[1] > 1024) { printf("bad option value\n"); return 2; }
  printf("CONFIGLUMA l=%u,%u,%u g=%u,%u,%u sh=%u n=%u bar=%u tex=%u t=%u,%u two=%u dir=%s\n", L[0], L[1], L[2], G[0], G[1], G[2], SH, N, BAR, TEX, T[0], T[1], TWO, DIR);
  if (getenv("CAPTRI_PARSE_ONLY")) { printf("PARSE OK\n"); return 0; }

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_1}; VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; vkEnumeratePhysicalDevices(in, &n, &pd); VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp);
  printf("DEVICE %s size %u,%u,%u threads %u memory %u\n", pp.deviceName, pp.limits.maxComputeWorkGroupSize[0], pp.limits.maxComputeWorkGroupSize[1], pp.limits.maxComputeWorkGroupSize[2],
    pp.limits.maxComputeWorkGroupInvocations, pp.limits.maxComputeSharedMemorySize);
  for (int i = 0; i < 3; i++) if (L[i] > pp.limits.maxComputeWorkGroupSize[i]) { printf("RESULT SKIP group size above the device limit\n"); return 0; }
  if (tg > pp.limits.maxComputeWorkGroupInvocations || 4 * SH > pp.limits.maxComputeSharedMemorySize) { printf("RESULT SKIP threads or threadgroup memory above the device limit\n"); return 0; }
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc}; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  VkBuffer b; void *bp; if (buffer(NW * 4, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, &b, &bp)) return 1;
  uint32_t *p = bp, *want = malloc(NW * 4); for (uint32_t i = 0; i < NW; i++) want[i] = p[i] = seed(i);
  VkCommandPoolCreateInfo pc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &pc, 0, &cp));
  VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 2}; VkCommandBuffer cbs[2]; CK(vkAllocateCommandBuffers(d, &ca, cbs));
  VkCommandBufferBeginInfo bg = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};

  VkImageView iv = 0; VkSampler sp = 0; VkImage im = 0; VkImageLayout il = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
  if (TEX) {
    VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(pd, VK_FORMAT_B8G8R8A8_UNORM, &fp);
    if (!((TEX == 1 ? fp.linearTilingFeatures : fp.optimalTilingFeatures) & VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT)) { printf("RESULT SKIP no such picture\n"); return 0; }
    VkImageCreateInfo mc = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = VK_FORMAT_B8G8R8A8_UNORM, .extent = {T[0], T[1], 1}, .mipLevels = 1, .arrayLayers = 1,
      .samples = 1, .tiling = TEX == 1 ? VK_IMAGE_TILING_LINEAR : VK_IMAGE_TILING_OPTIMAL, .usage = VK_IMAGE_USAGE_SAMPLED_BIT | (TEX == 2 ? VK_IMAGE_USAGE_TRANSFER_DST_BIT : 0),
      .initialLayout = TEX == 1 ? VK_IMAGE_LAYOUT_PREINITIALIZED : VK_IMAGE_LAYOUT_UNDEFINED};
    CK(vkCreateImage(d, &mc, 0, &im)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, im, &mr); int mt = memtype(mr.memoryTypeBits, TEX == 1 ? 6 : 1); if (mt < 0) { printf("FAIL no picture memory\n"); return 1; }
    VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt}; VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindImageMemory(d, im, m, 0));
    vkBeginCommandBuffer(cbs[1], &bg);
    if (TEX == 1) {
      uint8_t *t; CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, (void **)&t)); VkImageSubresource is = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0}; VkSubresourceLayout sl; vkGetImageSubresourceLayout(d, im, &is, &sl);
      printf("PICTURE offset %llu row %llu\n", (unsigned long long)sl.offset, (unsigned long long)sl.rowPitch);
      for (uint32_t y = 0; y < T[1]; y++) for (uint32_t x = 0; x < T[0]; x++) texel(x, y, t + sl.offset + y * sl.rowPitch + 4 * x);
    } else {
      VkBuffer sb; void *t; if (buffer(4 * T[0] * T[1], VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &sb, &t)) return 1;
      for (uint32_t y = 0; y < T[1]; y++) for (uint32_t x = 0; x < T[0]; x++) texel(x, y, (uint8_t *)t + 4 * (y * T[0] + x));
      layout(cbs[1], im, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 0, VK_ACCESS_TRANSFER_WRITE_BIT, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);
      VkBufferImageCopy bc = {.imageSubresource = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, .imageExtent = {T[0], T[1], 1}}; vkCmdCopyBufferToImage(cbs[1], sb, im, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &bc);
      layout(cbs[1], im, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, il, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT);
    }
    CK(vkEndCommandBuffer(cbs[1])); if (TEX == 2) { printf("SUBMIT copy\n"); fflush(stdout); if (submit(q, cbs[1])) return 1; }
    VkImageViewCreateInfo vc = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = im, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = VK_FORMAT_B8G8R8A8_UNORM, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
    CK(vkCreateImageView(d, &vc, 0, &iv)); VkSamplerCreateInfo sc = {.sType = VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO}; CK(vkCreateSampler(d, &sc, 0, &sp));
  }

  VkDescriptorSetLayoutBinding lb[2] = {{0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT, 0}, {1, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, VK_SHADER_STAGE_COMPUTE_BIT, 0}};
  VkDescriptorSetLayoutCreateInfo lc = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = TEX ? 2 : 1, .pBindings = lb}; VkDescriptorSetLayout dl; CK(vkCreateDescriptorSetLayout(d, &lc, 0, &dl));
  VkPipelineLayoutCreateInfo pl = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &dl}; VkPipelineLayout la; CK(vkCreatePipelineLayout(d, &pl, 0, &la));
  VkPipeline pi, pi2 = 0; if (pipeline("tri.comp.spv", la, &pi) || (TWO && pipeline("tri2.comp.spv", la, &pi2))) return 1;
  VkDescriptorPoolSize ps[2] = {{VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1}, {VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1}};
  VkDescriptorPoolCreateInfo dp = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = TEX ? 2 : 1, .pPoolSizes = ps}; VkDescriptorPool po; CK(vkCreateDescriptorPool(d, &dp, 0, &po));
  VkDescriptorSetAllocateInfo sa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = po, .descriptorSetCount = 1, .pSetLayouts = &dl}; VkDescriptorSet ds; CK(vkAllocateDescriptorSets(d, &sa, &ds));
  VkDescriptorBufferInfo bi = {b, 0, NW * 4}; VkDescriptorImageInfo ii = {sp, iv, il};
  VkWriteDescriptorSet w[2] = {{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = &bi},
    {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds, .dstBinding = 1, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, .pImageInfo = &ii}};
  vkUpdateDescriptorSets(d, TEX ? 2 : 1, w, 0, 0);

  VkCommandBuffer cb = cbs[0]; vkBeginCommandBuffer(cb, &bg);
  if (TEX == 1) layout(cb, im, VK_IMAGE_LAYOUT_PREINITIALIZED, il, VK_ACCESS_HOST_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT, VK_PIPELINE_STAGE_HOST_BIT, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT);
  vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pi); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_COMPUTE, la, 0, 1, &ds, 0, 0);
  for (uint32_t k = 0; k < N; k++) {
    if (k && BAR) mem(cb, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT);
    vkCmdDispatch(cb, G[0], G[1], G[2]);
  }
  if (TWO) { mem(cb, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT); vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pi2); vkCmdDispatch(cb, 1, 1, 1); }
  mem(cb, VK_PIPELINE_STAGE_HOST_BIT, VK_ACCESS_HOST_READ_BIT); CK(vkEndCommandBuffer(cb));
  printf("SUBMIT compute\n"); fflush(stdout); if (submit(q, cb)) return 1;

  uint32_t W = L[0] * G[0], H = L[1] * G[1], D = L[2] * G[2];
  for (uint32_t z = 0; z < D; z++) for (uint32_t y = 0; y < H; y++) for (uint32_t x = 0; x < W; x++) {
    uint32_t i = x + W * (y + H * z), r = 3 * i + 1;
    if (SH) { // the neighbour in the same group: the next thread, the first after the last
      uint32_t li = (x % L[0] + L[0] * (y % L[1] + L[1] * (z % L[2])) + 1) % tg;
      uint32_t nx = x / L[0] * L[0] + li % L[0], ny = y / L[1] * L[1] + li / L[0] % L[1], nz = z / L[2] * L[2] + li / (L[0] * L[1]);
      r += 5 * (nx + W * (ny + H * nz)) + 7;
    }
    if (TEX) { uint8_t t[4]; texel(x % T[0], y % T[1], t); r += t[2] | (uint32_t)t[1] << 8 | (uint32_t)t[0] << 16 | (uint32_t)t[3] << 24; }
    want[i] = r;
  }
  if (TWO) { uint32_t s = 0; for (int i = 0; i < 64; i++) s += want[i]; want[SUM] = s; }
  uint32_t ok = 0, wrong = 0;
  for (uint32_t i = 0; i < NW; i++) { if (p[i] == want[i]) ok++; else if (wrong++ < 8) printf("BAD word %u got 0x%08x want 0x%08x\n", i, p[i], want[i]); }
  printf("WORDS first 0x%08x last 0x%08x sum 0x%08x\n", p[0], p[nt - 1], p[SUM]);
  printf("RESULT %s ok=%u bad=%u\n", wrong ? "FAIL" : "PASS", ok, wrong); fflush(stdout);
  return wrong ? 1 : 0;
}
