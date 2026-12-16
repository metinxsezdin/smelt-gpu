// fill3 VALUE SIZE OFFSET: fill.c plus a full teardown (to record the free calls), for fulllog.c.
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
int main(int c, char **v) {
  uint32_t val = strtoul(v[1], 0, 0), size = strtoul(v[2], 0, 0), off = strtoul(v[3], 0, 0);
  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_1};
  VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd);
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc};
  VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = 1 << 20, .usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT};
  VkBuffer b; CK(vkCreateBuffer(d, &bc, 0, &b)); VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, b, &mr);
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp); int mt = -1;
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((mr.memoryTypeBits >> i & 1) && (mp.memoryTypes[i].propertyFlags & 6) == 6) { mt = i; break; }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = mt};
  VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, b, m, 0)); uint32_t *p; CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, (void **)&p)); memset(p, 0, 1 << 20);
  VkCommandPoolCreateInfo pc = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &pc, 0, &cp));
  VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1}; VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &ca, &cb));
  VkCommandBufferBeginInfo bi = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; vkBeginCommandBuffer(cb, &bi); vkCmdFillBuffer(cb, b, off, size, val); CK(vkEndCommandBuffer(cb));
  VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb}; CK(vkQueueSubmit(q, 1, &si, 0)); CK(vkQueueWaitIdle(q));
  uint32_t ok = 0; for (uint32_t i = 0; i < 1 << 18; i++) ok += p[i] == val; printf("RESULT words=%u expected=%u\n", ok, size / 4);
  vkUnmapMemory(d, m); vkFreeCommandBuffers(d, cp, 1, &cb); vkDestroyCommandPool(d, cp, 0); vkDestroyBuffer(d, b, 0); vkFreeMemory(d, m, 0);
  vkDestroyDevice(d, 0); vkDestroyInstance(in, 0); printf("TEARDOWN done\n"); return 0;
}
