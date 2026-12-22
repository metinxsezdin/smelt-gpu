// captri_stop: a captri source (-DSRC="...": captri6.c for vertex tests, captri12x.c for fragment tests) that ends where its render submit would be:
// the pipelines are compiled and the draw is recorded, pvr_dump() (vastop.so) writes the buffers, the process exits.
// No vkQueueSubmit in the binary. The texture upload, which is a submit of its own before the render (TEX), is skipped: texel
// contents do not matter for the code. 8-bit uniform reads are enabled when the device has them.
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
__attribute__((weak)) void pvr_dump(void);
static VkResult learn_submit(int tex) {
  static int n; if (tex && !n++) { printf("UPLOAD skipped\n"); return VK_SUCCESS; }
  if (pvr_dump) pvr_dump(); printf("COMPILED (no submit)\n"); fflush(stdout); _exit(0); }
static VkResult learn_device8(VkPhysicalDevice pd, const VkDeviceCreateInfo *ci, const VkAllocationCallbacks *a, VkDevice *d) {
  VkPhysicalDevice8BitStorageFeatures s = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_8BIT_STORAGE_FEATURES};
  VkPhysicalDeviceFeatures2 q = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &s}; vkGetPhysicalDeviceFeatures2(pd, &q);
  static const char *ext[16]; uint32_t n = ci->enabledExtensionCount; VkDeviceCreateInfo ib = *ci; VkPhysicalDeviceFeatures fe = {0}, have;
  if (getenv("LEARN_C0")) {     // targets with different blend state and write mask: needs independentBlend, or the state is not valid
    vkGetPhysicalDeviceFeatures(pd, &have); if (!have.independentBlend) { printf("FAIL independentBlend missing -8\n"); fflush(stdout); _exit(7); }
    for (const VkBaseInStructure *x = ci->pNext; x; x = x->pNext) if (x->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2) { printf("FAIL features2 in the chain -8\n"); fflush(stdout); _exit(7); }
    if (ci->pEnabledFeatures) fe = *ci->pEnabledFeatures; fe.independentBlend = VK_TRUE; ib.pEnabledFeatures = &fe; ci = &ib; printf("INDEPENDENT BLEND on\n"); }
  if (!getenv("LEARN_8BIT") || !s.uniformAndStorageBuffer8BitAccess || n > 14) return vkCreateDevice(pd, ci, a, d);
  for (uint32_t i = 0; i < n; i++) ext[i] = ci->ppEnabledExtensionNames[i];
  ext[n++] = "VK_KHR_8bit_storage"; VkDeviceCreateInfo c = *ci; s.storagePushConstant8 = 0; s.pNext = (void *)ci->pNext; c.pNext = &s; c.enabledExtensionCount = n; c.ppEnabledExtensionNames = ext;
  return vkCreateDevice(pd, &c, a, d); }
// c0only=1 (LEARN_C0): iOS's state of a pipeline with three targets: colour 0 as asked for, no blending and write mask 0 on the others
static VkResult learn_pipes(VkDevice d, VkPipelineCache c, uint32_t n, const VkGraphicsPipelineCreateInfo *ci, const VkAllocationCallbacks *a, VkPipeline *p) {
  if (!getenv("LEARN_C0") || n != 1 || !ci->pColorBlendState || ci->pColorBlendState->attachmentCount > 4) return vkCreateGraphicsPipelines(d, c, n, ci, a, p);
  VkPipelineColorBlendAttachmentState t[4]; VkPipelineColorBlendStateCreateInfo b = *ci->pColorBlendState; VkGraphicsPipelineCreateInfo g = *ci;
  for (uint32_t i = 0; i < b.attachmentCount; i++) { t[i] = b.pAttachments[i]; if (i) { t[i].blendEnable = VK_FALSE; t[i].colorWriteMask = 0; } }
  b.pAttachments = t; g.pColorBlendState = &b; printf("C0ONLY %u targets\n", b.attachmentCount); return vkCreateGraphicsPipelines(d, c, 1, &g, a, p); }
#define vkQueueSubmit(q, n, s, f) learn_submit((int)TEX)
#define vkWaitForFences(d, n, f, w, t) ((void)(f), VK_SUCCESS)
#define vkCreateDevice(pd, ci, a, d) learn_device8(pd, ci, a, d)
#define vkCreateGraphicsPipelines(d, c, n, ci, a, p) learn_pipes(d, c, n, ci, a, p)
#include SRC
