// capdma: how many DMAs a kernel's shared-data program has, how long they are and where they go. Our own GLSL kernels (tools/gencapdma.py) through the VENDOR's
// Vulkan driver, no iOS code. Capture with vadump_gfx.so at KickCDM (129.8). Built as captri: aarch64-linux-android33-clang -O2 -s -Wall -Wextra -Werror -lvulkan.
//   captri dir=D sets=S u=A[,B...] [push=WORDS]
//   sets   1 to 8 descriptor sets, each with memory of its own in the pool; D/tri.comp.spv was made for them
//   u      storage buffers in each set (S numbers); set 0 has the output buffer before them
//   push   words of push constants, up to 32
// One group of 64 threads. Thread i writes 3i + 1 + word i of every buffer + the sum of p[j] * (i + j). Worked out here; every other word unchanged.
#include <vulkan/vulkan.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define STEP 256u                 // words a buffer
#define MOST 65u                  // the output and 8 sets of 8
static const char *DIR = ".";
static uint32_t S = 1, U[8] = {1}, NU = 1, PUSH;
static uint32_t seed(uint32_t i) { i = (i + 1) * 0x9E3779B1u; i ^= i >> 15; i *= 0x85EBCA77u; return i ^ i >> 13; }

int main(int argc, char **argv) {
  int bad = 0;
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='), *q; if (!e) { printf("usage: see capdma.c\n"); return 2; } *e++ = 0; const char *o = argv[i];
    if (!strcmp(o, "dir")) DIR = e;
    else if (!strcmp(o, "sets")) { S = strtoul(e, &q, 0); bad |= *q != 0; }
    else if (!strcmp(o, "push")) { PUSH = strtoul(e, &q, 0); bad |= *q != 0; }
    else if (!strcmp(o, "u")) { for (NU = 0; NU < 8;) { U[NU++] = strtoul(e, &q, 0); if (*q != ',') break; e = q + 1; } bad |= *q != 0; }
    else { printf("unknown option %s\n", o); return 2; }
  }
  for (uint32_t s = 0; s < NU; s++) bad |= U[s] < 1 || U[s] > 8;
  if (bad || S < 1 || S > 8 || NU != S || PUSH > 32) { printf("bad option value\n"); return 2; }
  printf("CONFIGDMA sets=%u u=", S); for (uint32_t s = 0; s < S; s++) printf("%s%u", s ? "," : "", U[s]);
  printf(" push=%u dir=%s\n", PUSH, DIR);
  if (getenv("CAPTRI_PARSE_ONLY")) { printf("PARSE OK\n"); return 0; }

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_1}; VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd); VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp);
  uint32_t all = 1; for (uint32_t s = 0; s < S; s++) all += U[s];
  printf("DEVICE %s sets %u buffers %u push %u\n", pp.deviceName, pp.limits.maxBoundDescriptorSets, pp.limits.maxPerStageDescriptorStorageBuffers, pp.limits.maxPushConstantsSize);
  if (S > pp.limits.maxBoundDescriptorSets || all > pp.limits.maxPerStageDescriptorStorageBuffers || 4 * PUSH > pp.limits.maxPushConstantsSize) { printf("RESULT SKIP above a device limit\n"); return 0; }
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc}; VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = 4 * STEP * MOST, .usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT}; VkBuffer b; CK(vkCreateBuffer(d, &bc, 0, &b));
  VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, b, &mr); VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp); int mt = -1;
  for (uint32_t i = 0; i < mp.memoryTypeCount && mt < 0; i++) if ((mr.memoryTypeBits >> i & 1) && (mp.memoryTypes[i].propertyFlags & 6) == 6) mt = (int)i;
  if (mt < 0) { printf("FAIL no host memory\n"); return 1; }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt}; VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, b, m, 0));
  uint32_t *p; CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, (void **)&p)); static uint32_t want[STEP * MOST]; for (uint32_t i = 0; i < STEP * MOST; i++) want[i] = p[i] = seed(i);

  VkDescriptorSetLayout sl[8]; uint32_t k = 0; VkDescriptorBufferInfo bi[MOST]; VkWriteDescriptorSet w[MOST];
  for (uint32_t s = 0; s < S; s++) {
    VkDescriptorSetLayoutBinding lb[9]; uint32_t nb = U[s] + (s == 0);
    for (uint32_t i = 0; i < nb; i++) lb[i] = (VkDescriptorSetLayoutBinding){i, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT, 0};
    VkDescriptorSetLayoutCreateInfo lc = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = nb, .pBindings = lb}; CK(vkCreateDescriptorSetLayout(d, &lc, 0, &sl[s]));
  }
  VkPushConstantRange pcr = {VK_SHADER_STAGE_COMPUTE_BIT, 0, 4 * PUSH};
  VkPipelineLayoutCreateInfo pl = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = S, .pSetLayouts = sl, .pushConstantRangeCount = PUSH != 0, .pPushConstantRanges = &pcr}; VkPipelineLayout la; CK(vkCreatePipelineLayout(d, &pl, 0, &la));
  VkDescriptorPoolSize ps = {VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, all}; VkDescriptorPoolCreateInfo dp = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = S, .poolSizeCount = 1, .pPoolSizes = &ps}; VkDescriptorPool po; CK(vkCreateDescriptorPool(d, &dp, 0, &po));
  VkDescriptorSetAllocateInfo sa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = po, .descriptorSetCount = S, .pSetLayouts = sl}; VkDescriptorSet ds[8]; CK(vkAllocateDescriptorSets(d, &sa, ds));
  for (uint32_t s = 0; s < S; s++) for (uint32_t i = 0; i < U[s] + (s == 0); i++, k++) {
    bi[k] = (VkDescriptorBufferInfo){b, 4 * STEP * k, 4 * STEP};
    w[k] = (VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[s], .dstBinding = i, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = &bi[k]};
  }
  vkUpdateDescriptorSets(d, k, w, 0, 0);
  char fn[512]; snprintf(fn, sizeof fn, "%s/tri.comp.spv", DIR); static uint32_t code[65536]; FILE *f = fopen(fn, "rb"); if (!f) { printf("FAIL no %s\n", fn); return 1; } size_t cs = fread(code, 1, sizeof code, f); fclose(f);
  VkShaderModuleCreateInfo sc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = cs, .pCode = code}; VkShaderModule sm; CK(vkCreateShaderModule(d, &sc, 0, &sm));
  VkComputePipelineCreateInfo cc = {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,
    .stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = sm, .pName = "main"}, .layout = la}; VkPipeline pi; CK(vkCreateComputePipelines(d, 0, 1, &cc, 0, &pi));

  VkCommandPoolCreateInfo pc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &pc, 0, &cp));
  VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1}; VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &ca, &cb));
  VkCommandBufferBeginInfo bg = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; vkBeginCommandBuffer(cb, &bg);
  vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pi); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_COMPUTE, la, 0, S, ds, 0, 0);
  uint32_t pv[32]; for (uint32_t j = 0; j < 32; j++) pv[j] = seed(0x10000 + j);
  if (PUSH) vkCmdPushConstants(cb, la, VK_SHADER_STAGE_COMPUTE_BIT, 0, 4 * PUSH, pv);
  vkCmdDispatch(cb, 1, 1, 1);
  VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_SHADER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT};
  vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 1, &mb, 0, 0, 0, 0); CK(vkEndCommandBuffer(cb));
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe; CK(vkCreateFence(d, &fci, 0, &fe)); VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb};
  printf("SUBMIT compute\n"); fflush(stdout); CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull));

  for (uint32_t i = 0; i < 64; i++) {
    uint32_t r = 3 * i + 1; for (uint32_t a = 1; a < all; a++) r += seed(STEP * a + i);
    for (uint32_t j = 0; j < PUSH; j++) r += pv[j] * (i + j);
    want[i] = r;
  }
  uint32_t wrong = 0; for (uint32_t i = 0; i < STEP * MOST; i++) if (p[i] != want[i] && wrong++ < 8) printf("BAD word %u got 0x%08x want 0x%08x\n", i, p[i], want[i]);
  printf("RESULT %s bad=%u\n", wrong ? "FAIL" : "PASS", wrong); fflush(stdout);
  return wrong ? 1 : 0;
}
