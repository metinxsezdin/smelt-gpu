// lumaios: iOS's two UI compute kernels, compute_average_luma and compute_sum_luma, as metal2vulkan's modules through the VENDOR's Vulkan driver, bound as
// iDroid's runtime binds them, so vadump_gfx.so and fulllog_gfx.so keep the vendor's programs and the kick for them (as captrim2vc did for another
// kernel). Our own small Vulkan app. The two modules hold iOS's code: they lie in the capture's push/ folder alone, never in git.
// Built as captri: aarch64-linux-android33-clang -O2 -s -Wall -Wextra -Werror -lvulkan.
//   captri dir=D [fmt=16f|8] [t=W,H] [box=X0,Y0,X1,Y1] [g=1|2]
//   D/avg.comp.spv, D/sum.comp.spv. t: the picture (280,12 in the recording), in rows; box: the texels that count; g: groups in x of the first kernel
// Interface, read from the modules and metal2vulkan's description of them:
//   average: spec constants 0-2 and 6-8 the group's size, 3 "multi region" 0, 4 bytes of threadgroup memory 0, 5 "deep threadgroup" 0. Set 0 empty, set 1 the
//     runtime's eight arrays (0 sampled images, 7 one bit an element that says it is bound). Push 0..88: +0 v4 {first group, packed size}, +16 v4
//     {threads in all, 0 = as dispatched}, +32 buffer 0 and +40 buffer 2 as address - 2^31, +48 {element, format << 16}, +80 {start, length} of buffer 2.
//     Buffer 0: words {x0 | y0 << 16, x1 | y1 << 16, sums a thread, sums in all}. Thread (x, y) adds the 8 texels from (8x + x0, y + y0) on that lie
//     before (x1, y1); a tree over the group's memory adds the threads'; group (gx, gy) writes the v4 at buffer 2 + 16 (gx + gy * groups in x).
//   sum: spec 0-2 and 5-7 the size, 3 the memory, 4 deep. Push 0..64: +0 buffer 0, +8 buffer 1, +16 buffer 2, +24 zeros, +56 {start, length} of buffer 1.
//     Thread x adds buffer 1's v4 from n x on, n = word 2 of buffer 0, before word 3; thread 0 writes the v4 at buffer 2. n is the count of groups here.
// One command buffer: the first kernel, a compute-to-compute barrier, the second (one group of one thread), as in the recording.
// The texels are small whole multiples of 1/64 (or of 1/255 for fmt=8, compared to 1e-4), so every sum of the first is exact. Prints RESULT.
#include <vulkan/vulkan.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define SZ 4096u
#define EL 2u            // the picture's element of the images' array
#define BIAS 0x80000000ull
enum { PARAM = 0, SUMS = 256, OUT = 512, ZERO = 1024 }; // bytes in our buffer
static const char *DIR = ".";
static uint32_t T[2] = {280, 12}, B[4] = {0, 0, 280, 12}, G = 2, HALF = 1;
static VkPhysicalDevice pd; static VkDevice d;
static int memtype(uint32_t bits) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & 6) == 6) return (int)i;
  return -1;
}
static int nums(const char *e, uint32_t *v, int n) { for (int i = 0; i < n; i++) { char *q; v[i] = strtoul(e, &q, 0); if (q == e || *q != (i + 1 < n ? ',' : 0)) return 1; e = q + 1; } return 0; }
static uint32_t level(uint32_t x, uint32_t y, int c) { return c == 3 ? 64 : (x * (3 + 2 * c) + y * (7 + c) + c) % 65; } // 0..64
static uint16_t half64(uint32_t k) { // k / 64 as a half float, 0 <= k <= 64
  if (!k) return 0;
  int e = 31 - __builtin_clz(k); return (uint16_t)((uint32_t)(e - 6 + 15) << 10 | ((k << (10 - e)) & 0x3ff));
}
static double value(uint32_t x, uint32_t y, int c) { return HALF ? level(x, y, c) / 64.0 : (c == 3 ? 255 : level(x, y, c) * 3) / 255.0; }
static int pipeline(const char *name, uint32_t push, VkDescriptorSetLayout *sl, const uint32_t *sv, uint32_t ns, VkPipelineLayout *la, VkPipeline *pi) {
  char fn[512]; snprintf(fn, sizeof fn, "%s/%s", DIR, name); static uint32_t code[65536]; FILE *f = fopen(fn, "rb");
  if (!f) { printf("FAIL no %s\n", fn); return 1; } size_t cs = fread(code, 1, sizeof code, f); fclose(f);
  VkPushConstantRange pr = {VK_SHADER_STAGE_COMPUTE_BIT, 0, push};
  VkPipelineLayoutCreateInfo pl = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 2, .pSetLayouts = sl, .pushConstantRangeCount = 1, .pPushConstantRanges = &pr}; CK(vkCreatePipelineLayout(d, &pl, 0, la));
  VkShaderModuleCreateInfo sc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = cs, .pCode = code}; VkShaderModule sm; CK(vkCreateShaderModule(d, &sc, 0, &sm));
  VkSpecializationMapEntry me[9]; for (uint32_t i = 0; i < ns; i++) me[i] = (VkSpecializationMapEntry){i, 4 * i, 4};
  VkSpecializationInfo si = {ns, me, 4 * ns, sv};
  VkComputePipelineCreateInfo cc = {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,
    .stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = sm, .pName = "main", .pSpecializationInfo = &si}, .layout = *la};
  CK(vkCreateComputePipelines(d, 0, 1, &cc, 0, pi)); return 0;
}
static void barrier(VkCommandBuffer cb, VkPipelineStageFlags to, VkAccessFlags da) {
  VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_SHADER_WRITE_BIT, .dstAccessMask = da};
  vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, to, 0, 1, &mb, 0, 0, 0, 0);
}
static void p64(uint8_t *p, uint64_t v) { memcpy(p, &v, 8); }
static void p32(uint8_t *p, uint32_t a, uint32_t b) { memcpy(p, &a, 4); memcpy(p + 4, &b, 4); }

int main(int argc, char **argv) {
  int bad = 0;
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='); if (!e) { printf("usage: see lumaios.c\n"); return 2; } *e++ = 0; const char *o = argv[i];
    if (!strcmp(o, "dir")) DIR = e; else if (!strcmp(o, "t")) bad |= nums(e, T, 2); else if (!strcmp(o, "box")) bad |= nums(e, B, 4); else if (!strcmp(o, "g")) bad |= nums(e, &G, 1);
    else if (!strcmp(o, "fmt")) { HALF = !strcmp(e, "16f"); bad |= !HALF && strcmp(e, "8"); } else { printf("unknown option %s\n", o); return 2; }
  }
  if (bad || G < 1 || G > 2 || !T[0] || !T[1] || T[0] > 1024 || T[1] > 1024 || B[0] >= B[2] || B[1] >= B[3] || B[2] > T[0] || B[3] > T[1]) { printf("bad option value\n"); return 2; }
  printf("CONFIGLUMAIOS fmt=%s t=%u,%u box=%u,%u,%u,%u g=%u dir=%s\n", HALF ? "16f" : "8", T[0], T[1], B[0], B[1], B[2], B[3], G, DIR);
  if (getenv("CAPTRI_PARSE_ONLY")) { printf("PARSE OK\n"); return 0; }
  VkFormat fmt = HALF ? VK_FORMAT_R16G16B16A16_SFLOAT : VK_FORMAT_B8G8R8A8_UNORM;

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3}; VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; vkEnumeratePhysicalDevices(in, &n, &pd); VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp);
  printf("DEVICE %s api %u.%u memory %u\n", pp.deviceName, VK_VERSION_MAJOR(pp.apiVersion), VK_VERSION_MINOR(pp.apiVersion), pp.limits.maxComputeSharedMemorySize);
  if (pp.apiVersion < VK_API_VERSION_1_3) { printf("RESULT SKIP below Vulkan 1.3\n"); return 0; }
  VkPhysicalDeviceVulkan13Features h13 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES};
  VkPhysicalDeviceVulkan12Features h12 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .pNext = &h13};
  VkPhysicalDeviceFeatures2 hf = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &h12}; vkGetPhysicalDeviceFeatures2(pd, &hf);
  VkPhysicalDeviceVulkan13Features e13 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES};
  VkPhysicalDeviceVulkan12Features e12 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .pNext = &e13};
  VkPhysicalDeviceFeatures2 ef = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &e12};
  int miss = 0;
#define NEED(e, h, f) do { if (!(h).f) { printf("MISSING %s\n", #f); miss = 1; } (e).f = VK_TRUE; } while (0)
  NEED(ef.features, hf.features, shaderInt64); NEED(ef.features, hf.features, shaderSampledImageArrayDynamicIndexing); NEED(e12, h12, bufferDeviceAddress); NEED(e12, h12, runtimeDescriptorArray);
  NEED(e12, h12, descriptorBindingPartiallyBound); NEED(e12, h12, descriptorBindingUpdateUnusedWhilePending); NEED(e12, h12, descriptorBindingSampledImageUpdateAfterBind);
  NEED(e12, h12, descriptorBindingStorageImageUpdateAfterBind); NEED(e12, h12, descriptorBindingUniformTexelBufferUpdateAfterBind); NEED(e12, h12, descriptorBindingStorageTexelBufferUpdateAfterBind);
  NEED(e13, h13, shaderZeroInitializeWorkgroupMemory);
  if (miss || pp.limits.maxComputeSharedMemorySize < 16384 || pp.limits.maxComputeWorkGroupInvocations < 1024) { printf("RESULT SKIP a feature or a limit is missing\n"); return 0; }
  VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(pd, fmt, &fp); if (!(fp.linearTilingFeatures & VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT)) { printf("RESULT SKIP no such picture in rows\n"); return 0; }
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &ef, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc}; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  // Our data, by address; and the bits that say which elements are bound (131072 of them).
  VkBuffer b[2]; uint8_t *p[2]; uint64_t base = 0;
  for (int i = 0; i < 2; i++) {
    VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = i ? 16384 : SZ, .usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT}; CK(vkCreateBuffer(d, &bc, 0, &b[i]));
    VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, b[i], &mr); int mt = memtype(mr.memoryTypeBits); if (mt < 0) { printf("FAIL no host memory\n"); return 1; }
    VkMemoryAllocateFlagsInfo fl = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_FLAGS_INFO, .flags = VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT};
    VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &fl, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
    VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, b[i], m, 0)); CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, (void **)&p[i])); memset(p[i], 0, i ? 16384 : SZ);
  }
  VkBufferDeviceAddressInfo bai = {VK_STRUCTURE_TYPE_BUFFER_DEVICE_ADDRESS_INFO, .buffer = b[0]}; base = vkGetBufferDeviceAddress(d, &bai); printf("BDA 0x%llx\n", (unsigned long long)base);
  uint32_t par[4] = {B[0] | B[1] << 16, B[2] | B[3] << 16, G, G}; memcpy(p[0] + PARAM, par, 16); for (int i = 0; i < 16; i++) memset(p[0] + SUMS + 4 * i, 0x5a, 4), memset(p[0] + OUT + 4 * i, 0x5a, 4);
  p[1][EL / 8] |= (uint8_t)(1u << EL % 8);

  VkImageCreateInfo mc = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = fmt, .extent = {T[0], T[1], 1}, .mipLevels = 1, .arrayLayers = 1, .samples = 1,
    .tiling = VK_IMAGE_TILING_LINEAR, .usage = VK_IMAGE_USAGE_SAMPLED_BIT, .initialLayout = VK_IMAGE_LAYOUT_PREINITIALIZED}; VkImage im; CK(vkCreateImage(d, &mc, 0, &im));
  VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, im, &mr); int mt = memtype(mr.memoryTypeBits); if (mt < 0) { printf("FAIL no picture memory\n"); return 1; }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt}; VkDeviceMemory im_m; CK(vkAllocateMemory(d, &ma, 0, &im_m)); CK(vkBindImageMemory(d, im, im_m, 0));
  uint8_t *t; CK(vkMapMemory(d, im_m, 0, VK_WHOLE_SIZE, 0, (void **)&t)); VkImageSubresource is = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0}; VkSubresourceLayout yl; vkGetImageSubresourceLayout(d, im, &is, &yl);
  printf("PICTURE offset %llu row %llu\n", (unsigned long long)yl.offset, (unsigned long long)yl.rowPitch);
  for (uint32_t y = 0; y < T[1]; y++) for (uint32_t x = 0; x < T[0]; x++) for (int c = 0; c < 4; c++) {
    uint8_t *at = t + yl.offset + y * yl.rowPitch; uint32_t k = level(x, y, c);
    if (HALF) { uint16_t h = half64(k); memcpy(at + 8 * x + 2 * c, &h, 2); } else at[4 * x + (c == 3 ? 3 : 2 - c)] = (uint8_t)(c == 3 ? 255 : 3 * k);
  }
  VkImageViewCreateInfo vc = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = im, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = fmt, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}}; VkImageView iv; CK(vkCreateImageView(d, &vc, 0, &iv));

  // The runtime's sets (metal2vulkan's PipelineLayout of the first kernel; the second gets the same, unused).
  static const VkDescriptorType ty[8] = {VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, VK_DESCRIPTOR_TYPE_SAMPLER, VK_DESCRIPTOR_TYPE_SAMPLER, VK_DESCRIPTOR_TYPE_SAMPLER,
    VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER};
  static const uint32_t cnt[8] = {65536, 65536, 4000, 4000, 4000, 65536, 65536, 1};
  VkDescriptorSetLayoutBinding lb[8]; VkDescriptorBindingFlags bf[8]; VkDescriptorPoolSize ps[8];
  for (uint32_t i = 0; i < 8; i++) {
    lb[i] = (VkDescriptorSetLayoutBinding){i, ty[i], cnt[i], VK_SHADER_STAGE_ALL, 0}; ps[i] = (VkDescriptorPoolSize){ty[i], cnt[i]};
    bf[i] = i == 7 ? 0 : VK_DESCRIPTOR_BINDING_UPDATE_AFTER_BIND_BIT | VK_DESCRIPTOR_BINDING_UPDATE_UNUSED_WHILE_PENDING_BIT | VK_DESCRIPTOR_BINDING_PARTIALLY_BOUND_BIT;
  }
  VkDescriptorSetLayoutBindingFlagsCreateInfo lf = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_BINDING_FLAGS_CREATE_INFO, .bindingCount = 8, .pBindingFlags = bf};
  VkDescriptorSetLayoutCreateInfo l0 = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO}, l1 = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .pNext = &lf,
    .flags = VK_DESCRIPTOR_SET_LAYOUT_CREATE_UPDATE_AFTER_BIND_POOL_BIT, .bindingCount = 8, .pBindings = lb};
  VkDescriptorSetLayout sl[2]; CK(vkCreateDescriptorSetLayout(d, &l0, 0, &sl[0])); CK(vkCreateDescriptorSetLayout(d, &l1, 0, &sl[1]));
  VkDescriptorPoolCreateInfo dp = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .flags = VK_DESCRIPTOR_POOL_CREATE_UPDATE_AFTER_BIND_BIT, .maxSets = 2, .poolSizeCount = 8, .pPoolSizes = ps}; VkDescriptorPool po; CK(vkCreateDescriptorPool(d, &dp, 0, &po));
  VkDescriptorSetAllocateInfo sa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = po, .descriptorSetCount = 2, .pSetLayouts = sl}; VkDescriptorSet ds[2]; CK(vkAllocateDescriptorSets(d, &sa, ds));
  VkDescriptorBufferInfo bi = {b[1], 0, 16384}; VkDescriptorImageInfo ii = {0, iv, VK_IMAGE_LAYOUT_GENERAL};
  VkWriteDescriptorSet w[2] = {{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[1], .dstBinding = 0, .dstArrayElement = EL, .descriptorCount = 1, .descriptorType = ty[0], .pImageInfo = &ii},
    {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[1], .dstBinding = 7, .descriptorCount = 1, .descriptorType = ty[7], .pBufferInfo = &bi}};
  vkUpdateDescriptorSets(d, 2, w, 0, 0);

  uint32_t sa_[9] = {32, 32, 1, 0, 16384, 0, 32, 32, 1}, ss_[8] = {1, 1, 1, 16, 0, 1, 1, 1}; VkPipelineLayout la[2]; VkPipeline pi[2];
  if (pipeline("avg.comp.spv", 88, sl, sa_, 9, &la[0], &pi[0]) || pipeline("sum.comp.spv", 64, sl, ss_, 8, &la[1], &pi[1])) return 1;
  printf("PIPELINES ok\n"); fflush(stdout);
  uint8_t c0[88] = {0}, c1[64] = {0};
  p64(c0 + 32, base + PARAM - BIAS); p64(c0 + 40, base + SUMS - BIAS); p32(c0 + 48, EL, (HALF ? 115u : 80u) << 16); p32(c0 + 80, 0, 64);
  p64(c1, base + PARAM - BIAS); p64(c1 + 8, base + SUMS - BIAS); p64(c1 + 16, base + OUT - BIAS); p64(c1 + 24, base + ZERO); p32(c1 + 56, 0, 64);

  VkCommandPoolCreateInfo pc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &pc, 0, &cp));
  VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1}; VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &ca, &cb));
  VkCommandBufferBeginInfo bg = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; vkBeginCommandBuffer(cb, &bg);
  VkImageMemoryBarrier ib = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_HOST_WRITE_BIT, .dstAccessMask = VK_ACCESS_SHADER_READ_BIT, .oldLayout = VK_IMAGE_LAYOUT_PREINITIALIZED,
    .newLayout = VK_IMAGE_LAYOUT_GENERAL, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = im, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
  vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_HOST_BIT, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, 0, 0, 0, 0, 0, 1, &ib);
  vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pi[0]); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_COMPUTE, la[0], 0, 2, ds, 0, 0);
  vkCmdPushConstants(cb, la[0], VK_SHADER_STAGE_COMPUTE_BIT, 0, 88, c0); vkCmdDispatch(cb, G, 1, 1);
  barrier(cb, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT);
  vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pi[1]); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_COMPUTE, la[1], 0, 2, ds, 0, 0);
  vkCmdPushConstants(cb, la[1], VK_SHADER_STAGE_COMPUTE_BIT, 0, 64, c1); vkCmdDispatch(cb, 1, 1, 1);
  barrier(cb, VK_PIPELINE_STAGE_HOST_BIT, VK_ACCESS_HOST_READ_BIT); CK(vkEndCommandBuffer(cb));
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe; CK(vkCreateFence(d, &fci, 0, &fe)); VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb};
  printf("SUBMIT compute\n"); fflush(stdout); CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull));

  // Group g adds the columns from 256 g + x0 on, 256 of them, and 32 rows from y0 on, as far as the box goes.
  double want[3][4] = {{0}}; float got[4]; uint32_t wrong = 0;
  for (uint32_t y = B[1]; y < B[3] && y < B[1] + 32; y++) for (uint32_t x = B[0]; x < B[2] && x < B[0] + 256 * G; x++) for (int c = 0; c < 4; c++) { double v = value(x, y, c); want[(x - B[0]) / 256][c] += v; want[2][c] += v; }
  for (uint32_t k = 0; k < 3; k++) {
    if (k == 1 && G == 1) continue;
    memcpy(got, p[0] + (k == 2 ? OUT : SUMS + 16 * k), 16);
    for (int c = 0; c < 4; c++) if (!(fabs(got[c] - want[k][c]) <= (HALF ? 0 : 1e-4 * want[k][c]))) wrong++;
    printf("WORDS %s %g %g %g %g want %g %g %g %g\n", k == 2 ? "sum" : k ? "group1" : "group0", got[0], got[1], got[2], got[3], want[k][0], want[k][1], want[k][2], want[k][3]);
  }
  for (uint32_t i = 0; i < 16; i++) { uint32_t x; if (i >= 4 * G) { memcpy(&x, p[0] + SUMS + 4 * i, 4); wrong += x != 0x5a5a5a5a; } if (i >= 4) { memcpy(&x, p[0] + OUT + 4 * i, 4); wrong += x != 0x5a5a5a5a; } }
  printf("RESULT %s wrong=%u\n", wrong ? "FAIL" : "PASS", wrong); fflush(stdout);
  return wrong ? 1 : 0;
}
