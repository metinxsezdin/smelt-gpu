// asmrun SHADER.spv OLD.bin NEW.bin: runs one workgroup (32 invocations) of SHADER after replacing its machine code OLD by NEW.
// Nothing is submitted unless exactly one place holds OLD. Input v[i] = seed(i); prints all 1024 words. Made from comp.c.
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#include <stdint.h>
#include <unistd.h>
static uint32_t seed(uint32_t i) { i = (i + 1) * 0x9E3779B1u; i ^= i >> 15; i *= 0x85EBCA77u; return i ^ i >> 13; }
static int patch(const char *of, const char *nf) { // the program is at 0x3280 of a 16 KiB GPU-shared mapping
  static uint8_t o[256], w[256]; FILE *f = fopen(of, "rb"); size_t a1 = fread(o, 1, 256, f); fclose(f); f = fopen(nf, "rb"); size_t a2 = fread(w, 1, 256, f); fclose(f);
  if (a1 != 256 || a2 != 256) return -1;
  f = fopen("/proc/self/maps", "r"); char l[600]; volatile uint32_t *at[8]; int n = 0;
  while (f && fgets(l, sizeof l, f)) { uint64_t a, e; char pr[8];
    if (sscanf(l, "%lx-%lx %7s", &a, &e, pr) != 3 || pr[0] != 'r' || pr[1] != 'w' || !strstr(l, "renderD") || e - a != 16384) continue;
    volatile uint32_t *p = (volatile uint32_t *)(a + 0x3280); int k = 0; while (k < 64 && p[k] == ((uint32_t *)o)[k]) k++;
    if (k == 64 && n < 8) at[n++] = p; }
  if (f) fclose(f);
  if (n == 1) { for (int k = 0; k < 64; k++) at[0][k] = ((uint32_t *)w)[k]; __sync_synchronize(); }
  return n;
}
int main(int c, char **a) {
  static uint32_t code[65536]; FILE *f = fopen(a[1], "rb"); size_t cs = fread(code, 1, sizeof code, f); fclose(f);
  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_1}; VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd);
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc}; VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = 4096, .usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT}; VkBuffer b; CK(vkCreateBuffer(d, &bc, 0, &b)); VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, b, &mr);
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp); int mt = -1; for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((mr.memoryTypeBits >> i & 1) && (mp.memoryTypes[i].propertyFlags & 6) == 6) { mt = i; break; }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = mt}; VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, b, m, 0)); uint32_t *p; CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, (void **)&p)); for (uint32_t i = 0; i < 1024; i++) p[i] = seed(i);
  VkDescriptorSetLayoutBinding lb = {0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT}; VkDescriptorSetLayoutCreateInfo lc = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 1, .pBindings = &lb}; VkDescriptorSetLayout dl; CK(vkCreateDescriptorSetLayout(d, &lc, 0, &dl));
  VkPipelineLayoutCreateInfo pl = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &dl}; VkPipelineLayout la; CK(vkCreatePipelineLayout(d, &pl, 0, &la));
  VkShaderModuleCreateInfo sc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = cs, .pCode = code}; VkShaderModule sm; CK(vkCreateShaderModule(d, &sc, 0, &sm));
  VkComputePipelineCreateInfo cc = {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO, .stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = sm, .pName = "main"}, .layout = la}; VkPipeline pi; CK(vkCreateComputePipelines(d, 0, 1, &cc, 0, &pi));
  VkDescriptorPoolSize ps = {VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1}; VkDescriptorPoolCreateInfo dp = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = 1, .pPoolSizes = &ps}; VkDescriptorPool po; CK(vkCreateDescriptorPool(d, &dp, 0, &po));
  VkDescriptorSetAllocateInfo sa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = po, .descriptorSetCount = 1, .pSetLayouts = &dl}; VkDescriptorSet ds; CK(vkAllocateDescriptorSets(d, &sa, &ds));
  VkDescriptorBufferInfo bi = {b, 0, VK_WHOLE_SIZE}; VkWriteDescriptorSet w = {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = &bi}; vkUpdateDescriptorSets(d, 1, &w, 0, 0);
  VkCommandPoolCreateInfo pc = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &pc, 0, &cp)); VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1}; VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &ca, &cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; vkBeginCommandBuffer(cb, &bg); vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pi); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_COMPUTE, la, 0, 1, &ds, 0, 0); vkCmdDispatch(cb, 1, 1, 1); CK(vkEndCommandBuffer(cb));
  if (c < 4) return 2; int np = patch(a[2], a[3]); if (np != 1) { printf("FAIL patch places %d\n", np); return 1; }
  VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb}; CK(vkQueueSubmit(q, 1, &si, 0)); CK(vkQueueWaitIdle(q)); printf("WORDS"); for (int i = 0; i < 1024; i++) printf(" %08x", p[i]); printf("\n"); return 0;
}
