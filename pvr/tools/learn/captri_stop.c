// captri_stop: a captri source (-DSRC="...": captri6.c for vertex tests, captri12x.c for fragment tests) that ends where its render submit would be:
// the pipelines are compiled and the draw is recorded, pvr_dump() (vastop.so) writes the buffers, the process exits.
// No vkQueueSubmit in the binary. The texture upload, which is a submit of its own before the render (TEX), is skipped: texel
// contents do not matter for the code. 8-bit uniform reads are enabled when the device has them.
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
__attribute__((weak)) void pvr_dump(void);
static VkResult learn_submit(int tex) {
  static int n; if (tex && !n++) { printf("UPLOAD skipped\n"); return VK_SUCCESS; }
  if (pvr_dump) pvr_dump(); printf("COMPILED (no submit)\n"); fflush(stdout); _exit(0); }
static VkResult learn_device8_(VkPhysicalDevice pd, const VkDeviceCreateInfo *ci, const VkAllocationCallbacks *a, VkDevice *d) {
  VkPhysicalDevice8BitStorageFeatures s = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_8BIT_STORAGE_FEATURES};
  VkPhysicalDeviceFeatures2 q = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &s}; vkGetPhysicalDeviceFeatures2(pd, &q);
  static const char *ext[16]; uint32_t n = ci->enabledExtensionCount; VkDeviceCreateInfo ib = *ci; VkPhysicalDeviceFeatures fe = {0}, have;
  if (getenv("LEARN_C0") || getenv("LEARN_TGT")) {     // targets with different blend state and write mask: needs independentBlend, or the state is not valid
    vkGetPhysicalDeviceFeatures(pd, &have); if (!have.independentBlend) { printf("FAIL independentBlend missing -8\n"); fflush(stdout); _exit(7); }
    for (const VkBaseInStructure *x = ci->pNext; x; x = x->pNext) if (x->sType == VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2) { printf("FAIL features2 in the chain -8\n"); fflush(stdout); _exit(7); }
    if (ci->pEnabledFeatures) fe = *ci->pEnabledFeatures; fe.independentBlend = VK_TRUE; ib.pEnabledFeatures = &fe; ci = &ib; printf("INDEPENDENT BLEND on\n"); }
  static VkPhysicalDeviceDynamicRenderingFeatures dr = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES};
  if (getenv("LEARN_DYN")) {
    VkPhysicalDeviceFeatures2 qd = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &dr}; vkGetPhysicalDeviceFeatures2(pd, &qd);
    if (!dr.dynamicRendering) { printf("FAIL dynamicRendering missing -8\n"); fflush(stdout); _exit(7); }
    ib = *ci; dr.pNext = (void *)ib.pNext; ib.pNext = &dr; ci = &ib; printf("DYNAMIC RENDERING on\n");
    // dyn=2: a colour read in place through an input attachment, as iOS's runtime does it. The extension is newer than the NDK's header.
    static struct { VkStructureType sType; void *pNext; VkBool32 localRead; } lr = {(VkStructureType)1000232000, 0, 0}; static const char *lx[16];
    if (*getenv("LEARN_DYN") == '2') {
      VkPhysicalDeviceFeatures2 ql = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &lr}; vkGetPhysicalDeviceFeatures2(pd, &ql);
      if (!lr.localRead || n > 14) { printf("FAIL dynamicRenderingLocalRead missing -8\n"); fflush(stdout); _exit(7); }
      for (uint32_t i = 0; i < n; i++) lx[i] = ci->ppEnabledExtensionNames[i];
      lx[n++] = "VK_KHR_dynamic_rendering_local_read"; ib.ppEnabledExtensionNames = lx; ib.enabledExtensionCount = n; lr.pNext = (void *)ib.pNext; ib.pNext = &lr; printf("LOCAL READ on\n"); } }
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
static VkFormat learn_f(VkFormat f) { return getenv("LEARN_F016") && f == VK_FORMAT_B8G8R8A8_UNORM ? VK_FORMAT_R16G16B16A16_SFLOAT : f; }
static VkResult learn_rp(VkDevice d, const VkRenderPassCreateInfo *ci, const VkAllocationCallbacks *a, VkRenderPass *rp) {
  const VkSubpassDescription *s = ci->pSubpasses; LD.n = 0;
  if (getenv("LEARN_DYN")) {
    if (ci->subpassCount != 1 || s->pDepthStencilAttachment || (s->inputAttachmentCount && *getenv("LEARN_DYN") != '2') || s->colorAttachmentCount > 4) { printf("FAIL dyn=1 with this pass -8\n"); fflush(stdout); _exit(7); }
    for (; LD.n < s->colorAttachmentCount; LD.n++) { const VkAttachmentDescription *t = &ci->pAttachments[s->pColorAttachments[LD.n].attachment]; LD.f[LD.n] = t->format; LD.ld[LD.n] = t->loadOp; LD.st[LD.n] = t->storeOp; } }
  VkAttachmentDescription at[8]; VkRenderPassCreateInfo c = *ci; if (c.attachmentCount > 8) return vkCreateRenderPass(d, ci, a, rp);
  for (uint32_t i = 0; i < c.attachmentCount; i++) { at[i] = ci->pAttachments[i]; at[i].format = learn_f(at[i].format); }
  for (uint32_t i = 0; i < LD.n; i++) LD.f[i] = learn_f(LD.f[i]);
  c.pAttachments = at; return vkCreateRenderPass(d, &c, a, rp); }
static VkResult learn_fb(VkDevice d, const VkFramebufferCreateInfo *ci, const VkAllocationCallbacks *a, VkFramebuffer *fb) {
  for (uint32_t i = 0; i < LD.n; i++) LD.v[i] = ci->pAttachments[i];
  return vkCreateFramebuffer(d, ci, a, fb); }
static VkDevice learn_dev;
// f016=1 (LEARN_F016): the BGRA8 colour attachment, its view and its place in the pass are RGBA16F
static VkResult learn_image(VkDevice d, const VkImageCreateInfo *ci, const VkAllocationCallbacks *a, VkImage *i) {
  VkImageCreateInfo c = *ci; if (c.usage & VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT) c.format = learn_f(c.format); return vkCreateImage(d, &c, a, i); }
static VkResult learn_view(VkDevice d, const VkImageViewCreateInfo *ci, const VkAllocationCallbacks *a, VkImageView *v) { VkImageViewCreateInfo c = *ci; c.format = learn_f(c.format); return vkCreateImageView(d, &c, a, v); }
static void learn_begin(VkCommandBuffer cb, const VkRenderPassBeginInfo *bi, VkSubpassContents c) {
  if (!getenv("LEARN_DYN")) { vkCmdBeginRenderPass(cb, bi, c); return; }
  PFN_vkCmdBeginRendering f = (PFN_vkCmdBeginRendering)vkGetDeviceProcAddr(learn_dev, "vkCmdBeginRendering"); if (!f) { printf("FAIL no vkCmdBeginRendering -8\n"); fflush(stdout); _exit(7); }
  VkRenderingAttachmentInfo ra[4]; for (uint32_t i = 0; i < LD.n; i++) ra[i] = (VkRenderingAttachmentInfo){.sType = VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = LD.v[i],
    .imageLayout = *getenv("LEARN_DYN") == '2' ? VK_IMAGE_LAYOUT_GENERAL : VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, .loadOp = LD.ld[i], .storeOp = LD.st[i], .clearValue = bi->pClearValues[i]};
  VkRenderingInfo ri = {.sType = VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = bi->renderArea, .layerCount = 1, .colorAttachmentCount = LD.n, .pColorAttachments = ra}; f(cb, &ri); printf("DYN %u targets\n", LD.n); }
static void learn_end(VkCommandBuffer cb) {
  if (!getenv("LEARN_DYN")) { vkCmdEndRenderPass(cb); return; }
  PFN_vkCmdEndRendering f = (PFN_vkCmdEndRendering)vkGetDeviceProcAddr(learn_dev, "vkCmdEndRendering"); if (f) f(cb); }
// c0only=1 (LEARN_C0): iOS's state of a pipeline with three targets: colour 0 as asked for, no blending and write mask 0 on the others
// inst=N[,F] (LEARN_INST): the attributes behind the first (byte 16 on) come from a second binding, one step per instance, stride 24, over the same
// buffer; the draw has N instances from F on (at most 4 records fit). iOS's path shapes: a corner mask per vertex, a rectangle and a colour per instance.
// rec=N[,F]/SxD:loc.fmt@off,...[/SxD:...] (LEARN_REC): behind the per-vertex attributes up to 3 instance-rate bindings of their own: records of S bytes, one step every D
// instances, each with its attributes (fmt 1 to 4: so many floats, h: four halves). N instances from F on. The buffer is one of ours, 64 KiB of zeros; each binding starts at
// 0x1000 times its number. D above 1 needs vertexAttributeInstanceRateDivisor (KHR or EXT, the same structures).
static struct { uint32_t n, na, inst, first, stride[3], div[3]; VkVertexInputAttributeDescription a[12]; int on; } LR;
static VkPhysicalDevice learn_pd; static VkBuffer learn_rb;
static void learn_no(const char *w) { printf("FAIL %s -8\n", w); fflush(stdout); _exit(7); }
static int learn_rec(void) {
  static int done; const char *e = getenv("LEARN_REC"); if (!e || done++) return LR.on;
  char *p; LR.inst = strtoul(e, &p, 10); if (*p == ',') LR.first = strtoul(p + 1, &p, 10);
  while (*p == '/' && LR.n < 3) {
    uint32_t b = LR.n++; LR.stride[b] = strtoul(p + 1, &p, 10); if (*p != 'x') learn_no("rec"); LR.div[b] = strtoul(p + 1, &p, 10);
    do { if ((*p != ':' && *p != ',') || LR.na == 12) learn_no("rec");
      uint32_t l = strtoul(p + 1, &p, 10); if (*p++ != '.') learn_no("rec"); char f = *p++; if (*p != '@') learn_no("rec"); uint32_t o = strtoul(p + 1, &p, 10);
      VkFormat v = f == '1' ? VK_FORMAT_R32_SFLOAT : f == '2' ? VK_FORMAT_R32G32_SFLOAT : f == '3' ? VK_FORMAT_R32G32B32_SFLOAT : f == '4' ? VK_FORMAT_R32G32B32A32_SFLOAT : f == 'h' ? VK_FORMAT_R16G16B16A16_SFLOAT : VK_FORMAT_UNDEFINED;
      if (!v) learn_no("rec"); LR.a[LR.na++] = (VkVertexInputAttributeDescription){l, b + 1, v, o}; } while (*p == ','); }
  if (*p || !LR.n || !LR.inst) learn_no("rec"); LR.on = 1; return 1; }
static int learn_divides(void) { int k = 0; if (learn_rec()) for (uint32_t b = 0; b < LR.n; b++) k |= LR.div[b] != 1; return k; }
static VkResult learn_pipes_(VkDevice d, VkPipelineCache c, uint32_t n, const VkGraphicsPipelineCreateInfo *ci, const VkAllocationCallbacks *a, VkPipeline *p);
static VkResult learn_pipes_rec(VkDevice d, VkPipelineCache c, const VkGraphicsPipelineCreateInfo *ci, const VkAllocationCallbacks *a, VkPipeline *p) {
  VkGraphicsPipelineCreateInfo g = *ci; VkPipelineVertexInputStateCreateInfo v = *ci->pVertexInputState; VkVertexInputAttributeDescription t[16]; VkVertexInputBindingDescription b[4];
  VkVertexInputBindingDivisorDescriptionKHR q[3]; VkPipelineVertexInputDivisorStateCreateInfoKHR ds = {.sType = VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_DIVISOR_STATE_CREATE_INFO_KHR, .pVertexBindingDivisors = q}; uint32_t na = v.vertexAttributeDescriptionCount, nd = 0;
  if (v.vertexBindingDescriptionCount != 1 || na > 4) learn_no("rec: the vertex layout");
  b[0] = v.pVertexBindingDescriptions[0]; for (uint32_t i = 0; i < na; i++) t[i] = v.pVertexAttributeDescriptions[i];
  for (uint32_t i = 0; i < LR.na; i++) t[na + i] = LR.a[i];
  for (uint32_t i = 0; i < LR.n; i++) { b[i + 1] = (VkVertexInputBindingDescription){i + 1, LR.stride[i], VK_VERTEX_INPUT_RATE_INSTANCE}; if (LR.div[i] != 1) q[nd++] = (VkVertexInputBindingDivisorDescriptionKHR){i + 1, LR.div[i]}; }
  v.vertexBindingDescriptionCount = LR.n + 1; v.pVertexBindingDescriptions = b; v.vertexAttributeDescriptionCount = na + LR.na; v.pVertexAttributeDescriptions = t;
  if (nd) { ds.vertexBindingDivisorCount = nd; ds.pNext = v.pNext; v.pNext = &ds; }
  g.pVertexInputState = &v; printf("REC %s\n", getenv("LEARN_REC")); return learn_pipes_(d, c, 1, &g, a, p); }
static VkResult learn_pipes(VkDevice d, VkPipelineCache c, uint32_t n, const VkGraphicsPipelineCreateInfo *ci, const VkAllocationCallbacks *a, VkPipeline *p) {
  if (n == 1 && learn_rec()) return learn_pipes_rec(d, c, ci, a, p);
  if (!getenv("LEARN_INST") || n != 1) return learn_pipes_(d, c, n, ci, a, p);
  VkGraphicsPipelineCreateInfo g = *ci; VkPipelineVertexInputStateCreateInfo v = *ci->pVertexInputState; VkVertexInputAttributeDescription t[4]; int k = atoi(getenv("LEARN_INST"));
  if (v.vertexBindingDescriptionCount != 1 || v.vertexAttributeDescriptionCount > 4 || k < 1 || k > 4) { printf("FAIL inst -8\n"); fflush(stdout); _exit(7); }
  VkVertexInputBindingDescription b[2] = {v.pVertexBindingDescriptions[0], {1, 24, VK_VERTEX_INPUT_RATE_INSTANCE}};
  for (uint32_t i = 0; i < v.vertexAttributeDescriptionCount; i++) { t[i] = v.pVertexAttributeDescriptions[i]; if (t[i].offset >= 16) { t[i].binding = 1; t[i].offset -= 16; } }
  v.vertexBindingDescriptionCount = 2; v.pVertexBindingDescriptions = b; v.pVertexAttributeDescriptions = t; g.pVertexInputState = &v; printf("INST %s\n", getenv("LEARN_INST"));
  return learn_pipes_(d, c, n, &g, a, p); }
static void learn_bind(VkCommandBuffer cb, uint32_t first, uint32_t n, const VkBuffer *b, const VkDeviceSize *o) {
  if (learn_rec() && !first && n == 1) {
    if (!learn_rb) { // made as it is needed; nothing reads it, for nothing is submitted
      VkBufferCreateInfo bc = {.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = 0x10000, .usage = VK_BUFFER_USAGE_VERTEX_BUFFER_BIT}; VkMemoryRequirements q; VkDeviceMemory m; void *w = 0;
      if (vkCreateBuffer(learn_dev, &bc, 0, &learn_rb)) learn_no("rec: buffer"); vkGetBufferMemoryRequirements(learn_dev, learn_rb, &q);
      VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(learn_pd, &mp); uint32_t t = 0; const VkMemoryPropertyFlags f = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
      while (t < mp.memoryTypeCount && !((q.memoryTypeBits >> t & 1) && (mp.memoryTypes[t].propertyFlags & f) == f)) t++;
      VkMemoryAllocateInfo ma = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = q.size, .memoryTypeIndex = t};
      if (t == mp.memoryTypeCount || vkAllocateMemory(learn_dev, &ma, 0, &m) || vkBindBufferMemory(learn_dev, learn_rb, m, 0) || vkMapMemory(learn_dev, m, 0, VK_WHOLE_SIZE, 0, &w)) learn_no("rec: memory");
      memset(w, 0, 0x10000); }
    VkBuffer v[4] = {b[0]}; VkDeviceSize f[4] = {o[0]}; for (uint32_t i = 1; i <= LR.n; i++) { v[i] = learn_rb; f[i] = 0x1000 * i; }
    vkCmdBindVertexBuffers(cb, 0, LR.n + 1, v, f); return; }
  if (!getenv("LEARN_INST") || first || n != 1) { vkCmdBindVertexBuffers(cb, first, n, b, o); return; }
  VkBuffer v[2] = {b[0], b[0]}; VkDeviceSize f[2] = {o[0], o[0] + 16}; vkCmdBindVertexBuffers(cb, 0, 2, v, f); }
static void learn_draw(VkCommandBuffer cb, uint32_t v, uint32_t i, uint32_t fv, uint32_t fi) {
  if (learn_rec()) { vkCmdDraw(cb, v, LR.inst, fv, LR.first); return; }
  const char *e = getenv("LEARN_INST"); if (e) { const char *f = strchr(e, ','); i = (uint32_t)atoi(e); fi = f ? (uint32_t)atoi(f + 1) : 0; } vkCmdDraw(cb, v, i, fv, fi); }
static VkResult learn_pipes_(VkDevice d, VkPipelineCache c, uint32_t n, const VkGraphicsPipelineCreateInfo *ci, const VkAllocationCallbacks *a, VkPipeline *p) {
  VkGraphicsPipelineCreateInfo gd; VkPipelineRenderingCreateInfo pr = {.sType = VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = LD.n, .pColorAttachmentFormats = LD.f};
  if (getenv("LEARN_DYN") && n == 1) { gd = *ci; pr.pNext = gd.pNext; gd.pNext = &pr; gd.renderPass = VK_NULL_HANDLE; ci = &gd; }
  // tgt=N (LEARN_TGT): iOS's state of three targets. 1: colour 2 (red) alone written; 2: the same, added; 3: colour 0 premultiplied over and colour 2 written;
  // 4: colour 1 alone written; 5: the same, premultiplied over; 6: that and colour 2 written. The others have write mask 0
  if (getenv("LEARN_TGT") && n == 1 && ci->pColorBlendState && ci->pColorBlendState->attachmentCount <= 4) {
    int k = atoi(getenv("LEARN_TGT")); VkPipelineColorBlendAttachmentState t[4] = {0}; VkPipelineColorBlendStateCreateInfo b = *ci->pColorBlendState; VkGraphicsPipelineCreateInfo g = *ci;
    VkPipelineColorBlendAttachmentState over = {VK_TRUE, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, 15};
    if (k < 1 || k > 6 || b.attachmentCount < (k <= 3 || k == 6 ? 3u : 2u)) { printf("FAIL tgt=%d -8\n", k); fflush(stdout); _exit(7); }
    if (k <= 3 || k == 6) t[2].colorWriteMask = 1;
    if (k == 2) t[2] = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE, VK_BLEND_OP_ADD, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ZERO, VK_BLEND_OP_ADD, 1};
    if (k == 3) t[0] = over;
    if (k == 4) t[1].colorWriteMask = 15;
    if (k >= 5) t[1] = over;
    b.pAttachments = t; g.pColorBlendState = &b; printf("TGT %d of %u targets\n", k, b.attachmentCount); return vkCreateGraphicsPipelines(d, c, 1, &g, a, p); }
  if (!getenv("LEARN_C0") || n != 1 || !ci->pColorBlendState || ci->pColorBlendState->attachmentCount > 4) return vkCreateGraphicsPipelines(d, c, n, ci, a, p);
  VkPipelineColorBlendAttachmentState t[4]; VkPipelineColorBlendStateCreateInfo b = *ci->pColorBlendState; VkGraphicsPipelineCreateInfo g = *ci;
  for (uint32_t i = 0; i < b.attachmentCount; i++) { t[i] = b.pAttachments[i]; if (i) { t[i].blendEnable = VK_FALSE; t[i].colorWriteMask = 0; } }
  b.pAttachments = t; g.pColorBlendState = &b; printf("C0ONLY %u targets\n", b.attachmentCount); return vkCreateGraphicsPipelines(d, c, 1, &g, a, p); }
#define vkQueueSubmit(q, n, s, f) learn_submit((int)TEX)
#define vkWaitForFences(d, n, f, w, t) ((void)(f), VK_SUCCESS)
static VkResult learn_device8(VkPhysicalDevice pd, const VkDeviceCreateInfo *ci, const VkAllocationCallbacks *a, VkDevice *d) {
  VkDeviceCreateInfo c = *ci; static const char *ext[17]; static VkExtensionProperties xp[512]; uint32_t n = 512, k = ci->enabledExtensionCount; const char *name = 0; learn_pd = pd;
  static VkPhysicalDeviceVertexAttributeDivisorFeaturesKHR dv = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_FEATURES_KHR};
  if (learn_divides()) {
    vkEnumerateDeviceExtensionProperties(pd, 0, &n, xp); for (uint32_t i = 0; i < n; i++) if (!strcmp(xp[i].extensionName, "VK_KHR_vertex_attribute_divisor") || (!name && !strcmp(xp[i].extensionName, "VK_EXT_vertex_attribute_divisor"))) name = xp[i].extensionName;
    VkPhysicalDeviceFeatures2 q = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &dv}; if (name) vkGetPhysicalDeviceFeatures2(pd, &q);
    if (!dv.vertexAttributeInstanceRateDivisor || k > 15) learn_no("vertexAttributeInstanceRateDivisor missing");
    for (uint32_t i = 0; i < k; i++) ext[i] = ci->ppEnabledExtensionNames[i];
    ext[k++] = name; dv.vertexAttributeInstanceRateZeroDivisor = 0; dv.pNext = (void *)ci->pNext; c.pNext = &dv; c.enabledExtensionCount = k; c.ppEnabledExtensionNames = ext; printf("DIVISOR on (%s)\n", name); }
  VkResult r = learn_device8_(pd, &c, a, d); if (!r) learn_dev = *d; return r; }
#define vkCreateDevice(pd, ci, a, d) learn_device8(pd, ci, a, d)
#define vkCreateInstance(ci, a, i) learn_instance(ci, a, i)
#define vkCreateRenderPass(d, ci, a, p) learn_rp(d, ci, a, p)
#define vkCreateImage(d, ci, a, i) learn_image(d, ci, a, i)
#define vkCreateImageView(d, ci, a, v) learn_view(d, ci, a, v)
#define vkCreateFramebuffer(d, ci, a, p) learn_fb(d, ci, a, p)
#define vkCmdBeginRenderPass(cb, bi, c) learn_begin(cb, bi, c)
#define vkCmdEndRenderPass(cb) learn_end(cb)
#define vkCreateGraphicsPipelines(d, c, n, ci, a, p) learn_pipes(d, c, n, ci, a, p)
#define vkCmdBindVertexBuffers(cb, f, n, b, o) learn_bind(cb, f, n, b, o)
#define vkCmdDraw(cb, v, i, fv, fi) learn_draw(cb, v, i, fv, fi)
#include SRC
