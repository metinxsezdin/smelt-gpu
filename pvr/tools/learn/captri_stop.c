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
static VkResult learn_device8_(VkPhysicalDevice pd, const VkDeviceCreateInfo *ci, const VkAllocationCallbacks *a, VkDevice *d) {
  VkPhysicalDevice8BitStorageFeatures s = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_8BIT_STORAGE_FEATURES};
  VkPhysicalDeviceFeatures2 q = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &s}; vkGetPhysicalDeviceFeatures2(pd, &q);
  static const char *ext[16]; uint32_t n = ci->enabledExtensionCount; VkDeviceCreateInfo ib = *ci; VkPhysicalDeviceFeatures fe = {0}, have;
  if (getenv("LEARN_C0")) {     // targets with different blend state and write mask: needs independentBlend, or the state is not valid
    vkGetPhysicalDeviceFeatures(pd, &have); if (!have.independentBlend) { printf("FAIL independentBlend missing -8\n"); fflush(stdout); _exit(7); }
    for (const VkBaseInStructure *x = ci->pNext; x; x = x->pNext) if (x->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2) { printf("FAIL features2 in the chain -8\n"); fflush(stdout); _exit(7); }
    if (ci->pEnabledFeatures) fe = *ci->pEnabledFeatures; fe.independentBlend = VK_TRUE; ib.pEnabledFeatures = &fe; ci = &ib; printf("INDEPENDENT BLEND on\n"); }
  static VkPhysicalDeviceDynamicRenderingFeatures dr = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES};
  if (getenv("LEARN_DYN")) {
    VkPhysicalDeviceFeatures2 qd = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &dr}; vkGetPhysicalDeviceFeatures2(pd, &qd);
    if (!dr.dynamicRendering) { printf("FAIL dynamicRendering missing -8\n"); fflush(stdout); _exit(7); }
    ib = *ci; dr.pNext = (void *)ib.pNext; ib.pNext = &dr; ci = &ib; printf("DYNAMIC RENDERING on\n"); }
  if (!getenv("LEARN_8BIT") || !s.uniformAndStorageBuffer8BitAccess || n > 14) return vkCreateDevice(pd, ci, a, d);
  for (uint32_t i = 0; i < n; i++) ext[i] = ci->ppEnabledExtensionNames[i];
  ext[n++] = "VK_KHR_8bit_storage"; VkDeviceCreateInfo c = *ci; s.storagePushConstant8 = 0; s.pNext = (void *)ci->pNext; c.pNext = &s; c.enabledExtensionCount = n; c.ppEnabledExtensionNames = ext;
  return vkCreateDevice(pd, &c, a, d); }
// dyn=1 (LEARN_DYN): the pass is made with vkCmdBeginRendering, as iOS's runtime makes its own, instead of a VkRenderPass. That alone moves
// colour 0 to tile word 2 when RGBA16F lies behind it (capui1 r_dyn1). The render pass and framebuffer calls are kept for their formats and views;
// the images' layouts are not changed first, which a recorded and never submitted command buffer does not need. One subpass, no depth, no input attachment.
static struct { VkFormat f[4]; uint32_t n; VkAttachmentLoadOp ld[4]; VkAttachmentStoreOp st[4]; VkImageView v[4]; } LD;
static VkResult learn_instance(const VkInstanceCreateInfo *ci, const VkAllocationCallbacks *a, VkInstance *i) {
  if (!getenv("LEARN_DYN")) return vkCreateInstance(ci, a, i);
  VkApplicationInfo ai = *ci->pApplicationInfo; VkInstanceCreateInfo c = *ci; ai.apiVersion = VK_API_VERSION_1_3; c.pApplicationInfo = &ai; return vkCreateInstance(&c, a, i); }
static VkResult learn_rp(VkDevice d, const VkRenderPassCreateInfo *ci, const VkAllocationCallbacks *a, VkRenderPass *rp) {
  const VkSubpassDescription *s = ci->pSubpasses; LD.n = 0;
  if (getenv("LEARN_DYN")) {
    if (ci->subpassCount != 1 || s->pDepthStencilAttachment || s->inputAttachmentCount || s->colorAttachmentCount > 4) { printf("FAIL dyn=1 with this pass -8\n"); fflush(stdout); _exit(7); }
    for (; LD.n < s->colorAttachmentCount; LD.n++) { const VkAttachmentDescription *t = &ci->pAttachments[s->pColorAttachments[LD.n].attachment]; LD.f[LD.n] = t->format; LD.ld[LD.n] = t->loadOp; LD.st[LD.n] = t->storeOp; } }
  return vkCreateRenderPass(d, ci, a, rp); }
static VkResult learn_fb(VkDevice d, const VkFramebufferCreateInfo *ci, const VkAllocationCallbacks *a, VkFramebuffer *fb) {
  for (uint32_t i = 0; i < LD.n; i++) LD.v[i] = ci->pAttachments[i];
  return vkCreateFramebuffer(d, ci, a, fb); }
static VkDevice learn_dev;
static void learn_begin(VkCommandBuffer cb, const VkRenderPassBeginInfo *bi, VkSubpassContents c) {
  if (!getenv("LEARN_DYN")) { vkCmdBeginRenderPass(cb, bi, c); return; }
  PFN_vkCmdBeginRendering f = (PFN_vkCmdBeginRendering)vkGetDeviceProcAddr(learn_dev, "vkCmdBeginRendering"); if (!f) { printf("FAIL no vkCmdBeginRendering -8\n"); fflush(stdout); _exit(7); }
  VkRenderingAttachmentInfo ra[4]; for (uint32_t i = 0; i < LD.n; i++) ra[i] = (VkRenderingAttachmentInfo){.sType = VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = LD.v[i],
    .imageLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, .loadOp = LD.ld[i], .storeOp = LD.st[i], .clearValue = bi->pClearValues[i]};
  VkRenderingInfo ri = {.sType = VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = bi->renderArea, .layerCount = 1, .colorAttachmentCount = LD.n, .pColorAttachments = ra}; f(cb, &ri); printf("DYN %u targets\n", LD.n); }
static void learn_end(VkCommandBuffer cb) {
  if (!getenv("LEARN_DYN")) { vkCmdEndRenderPass(cb); return; }
  PFN_vkCmdEndRendering f = (PFN_vkCmdEndRendering)vkGetDeviceProcAddr(learn_dev, "vkCmdEndRendering"); if (f) f(cb); }
// c0only=1 (LEARN_C0): iOS's state of a pipeline with three targets: colour 0 as asked for, no blending and write mask 0 on the others
static VkResult learn_pipes(VkDevice d, VkPipelineCache c, uint32_t n, const VkGraphicsPipelineCreateInfo *ci, const VkAllocationCallbacks *a, VkPipeline *p) {
  VkGraphicsPipelineCreateInfo gd; VkPipelineRenderingCreateInfo pr = {.sType = VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = LD.n, .pColorAttachmentFormats = LD.f};
  if (getenv("LEARN_DYN") && n == 1) { gd = *ci; pr.pNext = gd.pNext; gd.pNext = &pr; gd.renderPass = VK_NULL_HANDLE; ci = &gd; }
  if (!getenv("LEARN_C0") || n != 1 || !ci->pColorBlendState || ci->pColorBlendState->attachmentCount > 4) return vkCreateGraphicsPipelines(d, c, n, ci, a, p);
  VkPipelineColorBlendAttachmentState t[4]; VkPipelineColorBlendStateCreateInfo b = *ci->pColorBlendState; VkGraphicsPipelineCreateInfo g = *ci;
  for (uint32_t i = 0; i < b.attachmentCount; i++) { t[i] = b.pAttachments[i]; if (i) { t[i].blendEnable = VK_FALSE; t[i].colorWriteMask = 0; } }
  b.pAttachments = t; g.pColorBlendState = &b; printf("C0ONLY %u targets\n", b.attachmentCount); return vkCreateGraphicsPipelines(d, c, 1, &g, a, p); }
#define vkQueueSubmit(q, n, s, f) learn_submit((int)TEX)
#define vkWaitForFences(d, n, f, w, t) ((void)(f), VK_SUCCESS)
static VkResult learn_device8(VkPhysicalDevice pd, const VkDeviceCreateInfo *ci, const VkAllocationCallbacks *a, VkDevice *d) { VkResult r = learn_device8_(pd, ci, a, d); if (!r) learn_dev = *d; return r; }
#define vkCreateDevice(pd, ci, a, d) learn_device8(pd, ci, a, d)
#define vkCreateInstance(ci, a, i) learn_instance(ci, a, i)
#define vkCreateRenderPass(d, ci, a, p) learn_rp(d, ci, a, p)
#define vkCreateFramebuffer(d, ci, a, p) learn_fb(d, ci, a, p)
#define vkCmdBeginRenderPass(cb, bi, c) learn_begin(cb, bi, c)
#define vkCmdEndRenderPass(cb) learn_end(cb)
#define vkCreateGraphicsPipelines(d, c, n, ci, a, p) learn_pipes(d, c, n, ci, a, p)
#include SRC
