// capcomp SHADER.spv [GROUPS [OFFSET [PAD]]]: asmrun.c without the code patch, for capturing a compute submit with
// fulllog.c / vadump.c. GROUPS workgroups (default 1); the storage buffer is bound at byte OFFSET (default 0) of a
// 4096+OFFSET buffer; PAD > 0 allocates an extra PAD-byte buffer first, to move the buffer's GPU address.
// Input v[i] = seed(i) (from OFFSET); prints all 1024 words. Goes only through the vendor Vulkan driver.
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#include <stdint.h>
#include <unistd.h>
static uint32_t seed(uint32_t i) { i = (i + 1) * 0x9E3779B1u; i ^= i >> 15; i *= 0x85EBCA77u; return i ^ i >> 13; }
int main(int c, char **a) {
  uint32_t G = c > 2 ? strtoul(a[2], 0, 0) : 1, OFF = c > 3 ? strtoul(a[3], 0, 0) : 0, PAD = c > 4 ? strtoul(a[4], 0, 0) : 0;
  static uint32_t code[65536]; FILE *f = fopen(a[1], "rb"); size_t cs = fread(code, 1, sizeof code, f); fclose(f);
  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_1}; VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd);
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc}; VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = 4096 + OFF, .usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT}; VkBuffer b; CK(vkCreateBuffer(d, &bc, 0, &b)); VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, b, &mr);
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp); int mt = -1; for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((mr.memoryTypeBits >> i & 1) && (mp.memoryTypes[i].propertyFlags & 6) == 6) { mt = i; break; }
  if (PAD) { VkMemoryAllocateInfo pa = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = PAD, .memoryTypeIndex = mt}; VkDeviceMemory pm; CK(vkAllocateMemory(d, &pa, 0, &pm)); }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = mt}; VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, b, m, 0)); uint32_t *p; CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, (void **)&p)); p += OFF / 4; for (uint32_t i = 0; i < 1024; i++) p[i] = seed(i);
  VkDescriptorSetLayoutBinding lb = {0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT}; VkDescriptorSetLayoutCreateInfo lc = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 1, .pBindings = &lb}; VkDescriptorSetLayout dl; CK(vkCreateDescriptorSetLayout(d, &lc, 0, &dl));
  VkPipelineLayoutCreateInfo pl = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &dl}; VkPipelineLayout la; CK(vkCreatePipelineLayout(d, &pl, 0, &la));
  VkShaderModuleCreateInfo sc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = cs, .pCode = code}; VkShaderModule sm; CK(vkCreateShaderModule(d, &sc, 0, &sm));
  VkComputePipelineCreateInfo cc = {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO, .stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = sm, .pName = "main"}, .layout = la}; VkPipeline pi; CK(vkCreateComputePipelines(d, 0, 1, &cc, 0, &pi));
  VkDescriptorPoolSize ps = {VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1}; VkDescriptorPoolCreateInfo dp = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = 1, .pPoolSizes = &ps}; VkDescriptorPool po; CK(vkCreateDescriptorPool(d, &dp, 0, &po));
  VkDescriptorSetAllocateInfo sa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = po, .descriptorSetCount = 1, .pSetLayouts = &dl}; VkDescriptorSet ds; CK(vkAllocateDescriptorSets(d, &sa, &ds));
  VkDescriptorBufferInfo bi = {b, OFF, 4096}; VkWriteDescriptorSet w = {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = &bi}; vkUpdateDescriptorSets(d, 1, &w, 0, 0);
  VkCommandPoolCreateInfo pc = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &pc, 0, &cp)); VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1}; VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &ca, &cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; vkBeginCommandBuffer(cb, &bg); vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pi); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_COMPUTE, la, 0, 1, &ds, 0, 0); vkCmdDispatch(cb, G, 1, 1); CK(vkEndCommandBuffer(cb));
  VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb}; CK(vkQueueSubmit(q, 1, &si, 0)); CK(vkQueueWaitIdle(q)); printf("WORDS"); for (int i = 0; i < 1024; i++) printf(" %08x", p[i]); printf("\n"); return 0;
}
