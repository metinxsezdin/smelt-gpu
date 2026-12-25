// capwrite: a kernel that writes a BGRA8 picture, beside a pass that draws the same one. Can iOS's small blur levels be dispatches (pvr/GPU-TIME-NOTES.md, section 7)? Our own GLSL through the VENDOR's
// Vulkan driver, no iOS code. Capture with vadump_gfx.so or fulllog_gfx.so. Built as captri: aarch64-linux-android33-clang -O2 -s -Wall -Wextra -Werror -lvulkan (make.sh).
//   captri q=1                                          says what the device allows for BGRA8 and RGBA8, sends nothing
//   captri dir=D w=W h=H [lv=N] [to=K] [n=M] [rows=1] [alias=1] [pat=P]
//   dir    D/tri.vert.spv, tri.frag.spv, tri.comp.spv: the function as a pass and as a kernel (groups of 8x8); pat.frag.spv: what fills the level before the first one written
//   lv     levels of the picture; to: the first level written, n: how many, each from the level before it, a barrier between two. to=0: level 0 alone, from nothing (D's function is a pattern)
//   rows   the kernel's picture in rows, in memory the CPU sees; else the driver's own layout. Always with storage usage, so never compressed
//   alias  the kernel writes through an RGBA8 view of the BGRA8 picture and exchanges red and blue itself; else through a BGRA8 view, without a format in the shader
//   pat    handed to the shaders: 0 a slope, 1 all 16,384 half floats from 0 to 2, 2 the 255 places where rounding changes, 32 floats to each side
// Two submits: the passes into picture A, then the dispatches into picture B and the copies of both for the CPU. PASS: A and B are the same in every byte of every level. DIFFERENT says how many and by how much.
#include <vulkan/vulkan.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define MOST 10
static const char *DIR = "."; static uint32_t W = 64, H = 28, LV = 1, TO, N = 1, ROWS, ALIAS, PAT, Q;
static VkPhysicalDevice pd; static VkDevice d;
static const VkFormat B8 = VK_FORMAT_B8G8R8A8_UNORM, R8 = VK_FORMAT_R8G8B8A8_UNORM;
typedef struct { VkImage i; VkImageView one[MOST], store[MOST]; } Img;

static int memtype(uint32_t bits, VkMemoryPropertyFlags want) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return (int)i;
  return -1;
}
static VkFormatFeatureFlags feats(VkFormat f, int rows) { VkFormatProperties p; vkGetPhysicalDeviceFormatProperties(pd, f, &p); return rows ? p.linearTilingFeatures : p.optimalTilingFeatures; }
static uint32_t side(uint32_t x, uint32_t l) { return x >> l ? x >> l : 1; }
// `kernel`: the picture the kernel writes; it alone is in rows where rows are asked for, for the bytes are compared, not the layout. In the driver's own layout both have every usage, so that they are laid alike.
static int image(Img *g, int kernel) {
  const int rows = ROWS && kernel; const VkImageUsageFlags none = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT, target = rows ? 0 : VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, storage = VK_IMAGE_USAGE_STORAGE_BIT;
  VkFormat two[2] = {B8, R8}; VkImageFormatListCreateInfo fl = {VK_STRUCTURE_TYPE_IMAGE_FORMAT_LIST_CREATE_INFO, .viewFormatCount = 2, .pViewFormats = two};
  VkImageCreateInfo ic = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .pNext = ALIAS ? &fl : 0, .flags = ALIAS ? VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT | VK_IMAGE_CREATE_EXTENDED_USAGE_BIT : 0, .imageType = VK_IMAGE_TYPE_2D, .format = B8,
    .extent = {W, H, 1}, .mipLevels = LV, .arrayLayers = 1, .samples = 1, .tiling = rows ? VK_IMAGE_TILING_LINEAR : VK_IMAGE_TILING_OPTIMAL,
    .usage = none | target | storage | (rows ? VK_IMAGE_USAGE_TRANSFER_DST_BIT : 0)};
  VkImageFormatProperties fp; VkResult ok = vkGetPhysicalDeviceImageFormatProperties(pd, B8, ic.imageType, ic.tiling, ic.usage, ic.flags, &fp);
  if (ok || fp.maxMipLevels < LV) { printf("RESULT SKIP the device makes no such picture for the %s (%d, %u levels)\n", kernel ? "kernel" : "pass", ok, ok ? 0 : fp.maxMipLevels); return 2; }
  CK(vkCreateImage(d, &ic, 0, &g->i)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, g->i, &mr);
  int mt = rows ? memtype(mr.memoryTypeBits, 6) : memtype(mr.memoryTypeBits, 1); if (mt < 0) { printf("FAIL no memory for the picture\n"); return 1; }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt}; VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindImageMemory(d, g->i, m, 0));
  VkSubresourceLayout sl = {0}; if (rows) { VkImageSubresource s = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0}; vkGetImageSubresourceLayout(d, g->i, &s, &sl); }
  printf("IMAGE %ux%u levels %u %s: %llu bytes, row %llu\n", W, H, LV, rows ? "rows" : "optimal", (unsigned long long)mr.size, (unsigned long long)sl.rowPitch);
  for (uint32_t l = 0; l < LV; l++) for (int s = 0; s < 2; s++) {
    // A view says what it is used for: BGRA8 may have no storage of its own where the alias is asked for.
    VkImageViewUsageCreateInfo u = {VK_STRUCTURE_TYPE_IMAGE_VIEW_USAGE_CREATE_INFO, .usage = s ? storage : target | VK_IMAGE_USAGE_SAMPLED_BIT};
    VkImageViewCreateInfo v = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .pNext = &u, .image = g->i, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = s && ALIAS ? R8 : B8, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, l, 1, 0, 1}};
    CK(vkCreateImageView(d, &v, 0, s ? &g->store[l] : &g->one[l])); }
  return 0;
}
static int module(const char *name, VkShaderModule *sm) {
  char fn[512]; snprintf(fn, sizeof fn, "%s/%s", DIR, name); static uint32_t code[65536]; FILE *f = fopen(fn, "rb"); if (!f) { printf("FAIL no %s\n", fn); return 1; }
  size_t cs = fread(code, 1, sizeof code, f); fclose(f); VkShaderModuleCreateInfo sc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = cs, .pCode = code}; CK(vkCreateShaderModule(d, &sc, 0, sm)); return 0;
}
static int pass_pipe(const char *frag, VkPipelineLayout la, VkPipeline *p) {
  VkShaderModule v, f; if (module("tri.vert.spv", &v) || module(frag, &f)) return 1;
  VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = v, .pName = "main"}, {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .module = f, .pName = "main"}};
  VkPipelineVertexInputStateCreateInfo vi = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO}; VkPipelineInputAssemblyStateCreateInfo ia = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
  VkPipelineViewportStateCreateInfo vp = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .scissorCount = 1}; VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .lineWidth = 1};
  VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = 1}; VkPipelineColorBlendAttachmentState ba = {.colorWriteMask = 15};
  VkPipelineColorBlendStateCreateInfo cb = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = 1, .pAttachments = &ba}; VkDynamicState dy[2] = {VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR};
  VkPipelineDynamicStateCreateInfo ds = {VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, .dynamicStateCount = 2, .pDynamicStates = dy}; VkPipelineRenderingCreateInfo ri = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = 1, .pColorAttachmentFormats = &B8};
  VkGraphicsPipelineCreateInfo g = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .pNext = &ri, .stageCount = 2, .pStages = st, .pVertexInputState = &vi, .pInputAssemblyState = &ia, .pViewportState = &vp, .pRasterizationState = &rs,
    .pMultisampleState = &ms, .pColorBlendState = &cb, .pDynamicState = &ds, .layout = la}; CK(vkCreateGraphicsPipelines(d, 0, 1, &g, 0, p)); return 0;
}
static void wall(VkCommandBuffer c, VkPipelineStageFlags a, VkAccessFlags wa, VkPipelineStageFlags b, VkAccessFlags wb) { VkMemoryBarrier m = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = wa, .dstAccessMask = wb}; vkCmdPipelineBarrier(c, a, b, 0, 1, &m, 0, 0, 0, 0); }
static int submit(VkQueue q, VkCommandBuffer c) {
  CK(vkEndCommandBuffer(c)); VkFenceCreateInfo fc = {VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence f; CK(vkCreateFence(d, &fc, 0, &f));
  VkSubmitInfo s = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &c}; CK(vkQueueSubmit(q, 1, &s, f)); CK(vkWaitForFences(d, 1, &f, VK_TRUE, 2000000000ull)); return 0;
}
static int num(const char *a, const char *k, uint32_t *v) { size_t n = strlen(k); if (strncmp(a, k, n) || a[n] != '=') return 0; *v = (uint32_t)strtoul(a + n + 1, 0, 0); return 1; }

int main(int argc, char **argv) {
  for (int i = 1; i < argc; i++) {
    const char *a = argv[i]; if (!strncmp(a, "dir=", 4)) { DIR = a + 4; continue; }
    if (!(num(a, "w", &W) || num(a, "h", &H) || num(a, "lv", &LV) || num(a, "to", &TO) || num(a, "n", &N) || num(a, "rows", &ROWS) || num(a, "alias", &ALIAS) || num(a, "pat", &PAT) || num(a, "q", &Q))) { printf("FAIL what is %s\n", a); return 2; } }
  if (!W || !H || W > 1024 || H > 1024 || !LV || LV > MOST || !N || TO + N > LV || (!TO && N != 1) || (ROWS && LV > 1)) { printf("FAIL usage\n"); return 2; }
  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3}; VkInstanceCreateInfo ii = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai}; VkInstance in; CK(vkCreateInstance(&ii, 0, &in));
  uint32_t n = 1; VkResult er = vkEnumeratePhysicalDevices(in, &n, &pd); if ((er && er != VK_INCOMPLETE) || !n) { printf("FAIL no device\n"); return 1; }
  VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp); VkPhysicalDeviceFeatures pf; vkGetPhysicalDeviceFeatures(pd, &pf);
  const VkFormatFeatureFlags ST = VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT;
  printf("DEVICE %s; storage: BGRA8 optimal %d rows %d, RGBA8 optimal %d rows %d; writes without a format %d\n", pp.deviceName, !!(feats(B8, 0) & ST), !!(feats(B8, 1) & ST), !!(feats(R8, 0) & ST), !!(feats(R8, 1) & ST), pf.shaderStorageImageWriteWithoutFormat);
  if (Q) { printf("RESULT PASS query alone\n"); return 0; }
  if (!(feats(ALIAS ? R8 : B8, (int)ROWS) & ST)) { printf("RESULT SKIP no storage for this format and layout\n"); return 0; }
  if (!pf.shaderStorageImageWriteWithoutFormat) { printf("RESULT SKIP no writes without a format\n"); return 0; }
  VkQueueFamilyProperties qf[8]; n = 8; vkGetPhysicalDeviceQueueFamilyProperties(pd, &n, qf); uint32_t fam = 0; while (fam < n && (qf[fam].queueFlags & 3) != 3) fam++; if (fam == n) { printf("FAIL no queue\n"); return 1; }
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = fam, .queueCount = 1, .pQueuePriorities = &pr};
  VkPhysicalDeviceVulkan13Features f13 = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES, .dynamicRendering = VK_TRUE}; VkPhysicalDeviceFeatures want = {.shaderStorageImageWriteWithoutFormat = VK_TRUE};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &f13, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc, .pEnabledFeatures = &want}; CK(vkCreateDevice(pd, &dc, 0, &d));
  VkQueue q; vkGetDeviceQueue(d, fam, 0, &q); Img A = {0}, B = {0}; int r = image(&A, 0); if (r || (r = image(&B, 1))) return r == 2 ? 0 : 1;

  VkSamplerCreateInfo sa = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .addressModeU = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .addressModeV = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .addressModeW = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE}; VkSampler smp; CK(vkCreateSampler(d, &sa, 0, &smp));
  const VkShaderStageFlags both = VK_SHADER_STAGE_FRAGMENT_BIT | VK_SHADER_STAGE_COMPUTE_BIT;
  VkDescriptorSetLayoutBinding bs[2] = {{0, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, both, 0}, {1, VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, 1, VK_SHADER_STAGE_COMPUTE_BIT, 0}};
  VkDescriptorSetLayoutCreateInfo lc = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 2, .pBindings = bs}; VkDescriptorSetLayout sl; CK(vkCreateDescriptorSetLayout(d, &lc, 0, &sl));
  VkPushConstantRange pc = {both, 0, 16}; VkPipelineLayoutCreateInfo pl = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &sl, .pushConstantRangeCount = 1, .pPushConstantRanges = &pc}; VkPipelineLayout la; CK(vkCreatePipelineLayout(d, &pl, 0, &la));
  VkPipeline draw, fill = 0, comp; if (pass_pipe("tri.frag.spv", la, &draw) || (TO && pass_pipe("pat.frag.spv", la, &fill))) return 1;
  VkShaderModule cm; if (module("tri.comp.spv", &cm)) return 1;
  VkComputePipelineCreateInfo cc = {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO, .stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = cm, .pName = "main"}, .layout = la}; CK(vkCreateComputePipelines(d, 0, 1, &cc, 0, &comp));
  VkDescriptorPoolSize ps[2] = {{VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 2 * MOST}, {VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, 2 * MOST}}; VkDescriptorPoolCreateInfo dp = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 2 * MOST, .poolSizeCount = 2, .pPoolSizes = ps}; VkDescriptorPool pool; CK(vkCreateDescriptorPool(d, &dp, 0, &pool));
  VkDescriptorSet set[2][MOST]; // [picture][level written]: the level before it, and the level
  for (int g = 0; g < 2; g++) for (uint32_t l = 0; l < LV; l++) {
    Img *m = g ? &B : &A; VkDescriptorSetAllocateInfo aa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = pool, .descriptorSetCount = 1, .pSetLayouts = &sl}; CK(vkAllocateDescriptorSets(d, &aa, &set[g][l]));
    VkDescriptorImageInfo rd = {smp, m->one[l ? l - 1 : 0], VK_IMAGE_LAYOUT_GENERAL}, wr = {0, m->store[l], VK_IMAGE_LAYOUT_GENERAL};
    VkWriteDescriptorSet w[2] = {{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = set[g][l], .dstBinding = 0, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, .pImageInfo = &rd}, {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = set[g][l], .dstBinding = 1, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, .pImageInfo = &wr}};
    vkUpdateDescriptorSets(d, g ? 2 : 1, w, 0, 0); } // the passes write no storage
  VkDeviceSize one = 0, at[MOST]; for (uint32_t l = 0; l < LV; l++) { at[l] = one; one += 4ull * side(W, l) * side(H, l); }
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = 2 * one, .usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT}; VkBuffer back; CK(vkCreateBuffer(d, &bc, 0, &back)); VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, back, &mr);
  int mt = memtype(mr.memoryTypeBits, 6); if (mt < 0) { printf("FAIL no host memory\n"); return 1; } VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt}; VkDeviceMemory bm; uint8_t *p;
  CK(vkAllocateMemory(d, &ma, 0, &bm)); CK(vkBindBufferMemory(d, back, bm, 0)); CK(vkMapMemory(d, bm, 0, VK_WHOLE_SIZE, 0, (void **)&p)); memset(p, 0xa5, 2 * one);
  VkCommandPoolCreateInfo cp = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .queueFamilyIndex = fam}; VkCommandPool po; CK(vkCreateCommandPool(d, &cp, 0, &po)); VkCommandBuffer c[2]; VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = po, .commandBufferCount = 2}; CK(vkAllocateCommandBuffers(d, &ca, c));
  VkCommandBufferBeginInfo be = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; CK(vkBeginCommandBuffer(c[0], &be)); CK(vkBeginCommandBuffer(c[1], &be));
  const VkPipelineStageFlags out = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, fs = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, cs = VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, all = VK_PIPELINE_STAGE_ALL_COMMANDS_BIT;
  VkImageMemoryBarrier ib[2]; for (int g = 0; g < 2; g++) ib[g] = (VkImageMemoryBarrier){VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .dstAccessMask = VK_ACCESS_MEMORY_WRITE_BIT, .newLayout = VK_IMAGE_LAYOUT_GENERAL, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
    .image = g ? B.i : A.i, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, LV, 0, 1}};
  vkCmdPipelineBarrier(c[0], VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, all, 0, 0, 0, 0, 0, 2, ib);
  // The passes: every level cleared, the level before the first written one filled in both, then the function into A.
  const VkClearColorValue mark = {{1, 0, 1, 0}}; const VkImageSubresourceRange whole = {VK_IMAGE_ASPECT_COLOR_BIT, 0, LV, 0, 1};
  for (int g = 0; g < 2; g++) for (uint32_t l = 0; l < LV; l++) {
    if (g && ROWS) { vkCmdClearColorImage(c[0], B.i, VK_IMAGE_LAYOUT_GENERAL, &mark, 1, &whole); continue; }
    int fills = TO && l == TO - 1, draws = !g && l >= TO && l < TO + N; uint32_t w = side(W, l), h = side(H, l); int32_t push[4] = {(int32_t)w, (int32_t)h, fills ? 0 : (int32_t)PAT, 0};
    VkRenderingAttachmentInfo ra = {VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = (g ? &B : &A)->one[l], .imageLayout = VK_IMAGE_LAYOUT_GENERAL, .loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR, .storeOp = VK_ATTACHMENT_STORE_OP_STORE, .clearValue = {.color = mark}};
    VkRenderingInfo ri = {VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = {{0, 0}, {w, h}}, .layerCount = 1, .colorAttachmentCount = 1, .pColorAttachments = &ra}; VkViewport vp = {0, 0, (float)w, (float)h, 0, 1};
    vkCmdBeginRendering(c[0], &ri);
    if (fills || draws) { vkCmdBindPipeline(c[0], VK_PIPELINE_BIND_POINT_GRAPHICS, fills ? fill : draw); vkCmdBindDescriptorSets(c[0], VK_PIPELINE_BIND_POINT_GRAPHICS, la, 0, 1, &set[g][l], 0, 0); vkCmdPushConstants(c[0], la, both, 0, 16, push);
      vkCmdSetViewport(c[0], 0, 1, &vp); vkCmdSetScissor(c[0], 0, 1, &ri.renderArea); vkCmdDraw(c[0], 3, 1, 0, 0); }
    vkCmdEndRendering(c[0]); wall(c[0], out, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, fs | cs | out, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT); }
  if (submit(q, c[0])) return 1;
  vkCmdBindPipeline(c[1], VK_PIPELINE_BIND_POINT_COMPUTE, comp);
  for (uint32_t l = TO; l < TO + N; l++) {
    if (l > TO) wall(c[1], cs, VK_ACCESS_SHADER_WRITE_BIT, cs, VK_ACCESS_SHADER_READ_BIT);
    int32_t push[4] = {(int32_t)side(W, l), (int32_t)side(H, l), (int32_t)PAT, (int32_t)ALIAS}; vkCmdBindDescriptorSets(c[1], VK_PIPELINE_BIND_POINT_COMPUTE, la, 0, 1, &set[1][l], 0, 0);
    vkCmdPushConstants(c[1], la, both, 0, 16, push); vkCmdDispatch(c[1], (side(W, l) + 7) / 8, (side(H, l) + 7) / 8, 1); }
  wall(c[1], all, VK_ACCESS_MEMORY_WRITE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_ACCESS_TRANSFER_READ_BIT);
  for (int g = 0; g < 2; g++) for (uint32_t l = 0; l < LV; l++) { VkBufferImageCopy k = {.bufferOffset = (VkDeviceSize)g * one + at[l], .imageSubresource = {VK_IMAGE_ASPECT_COLOR_BIT, l, 0, 1}, .imageExtent = {side(W, l), side(H, l), 1}};
    vkCmdCopyImageToBuffer(c[1], g ? B.i : A.i, VK_IMAGE_LAYOUT_GENERAL, back, 1, &k); }
  wall(c[1], VK_PIPELINE_STAGE_TRANSFER_BIT, VK_ACCESS_TRANSFER_WRITE_BIT, VK_PIPELINE_STAGE_HOST_BIT, VK_ACCESS_HOST_READ_BIT); if (submit(q, c[1])) return 1;
  uint32_t no = 0; int most = 0;
  for (uint32_t l = 0; l < LV; l++) { uint32_t bad = 0, px = side(W, l) * side(H, l), left = 0; int by = 0; const uint8_t *a = p + at[l], *b = p + one + at[l], clear[4] = {255, 0, 255, 0};
    for (uint32_t i = 0; i < px; i++) { int x = 0; for (int k = 0; k < 4; k++) { int e = abs(a[4 * i + k] - b[4 * i + k]); if (e > x) x = e; } if (x) { if (!bad) printf("  first at %u,%u: pass %02x%02x%02x%02x kernel %02x%02x%02x%02x\n", i % side(W, l), i / side(W, l), a[4*i], a[4*i+1], a[4*i+2], a[4*i+3], b[4*i], b[4*i+1], b[4*i+2], b[4*i+3]); bad++; if (x > by) by = x; }
      left += !memcmp(b + 4 * i, clear, 4); }
    int made = l >= TO && l < TO + N; if (made && left == px) { printf("  level %u: the kernel wrote nothing\n", l); no += px; }
    printf("LEVEL %u %ux%u%s: %u of %u pixels differ, by %d at most\n", l, side(W, l), side(H, l), made ? " written" : "", bad, px, by); no += bad; if (by > most) most = by; }
  if (!TO && PAT) { // Which rounding is it? Blue holds the value: byte = v x 255, to the nearest, halves up or to even; exact in double.
    uint32_t e[2] = {0, 0}, pass = 0; for (uint32_t i = 0; i < W * H && i < 16384; i++) { float v; if (PAT == 1) v = (float)(i & 0x7c00 ? ldexp(1024 + (i & 1023), (int)(i >> 10) - 25) : ldexp(i & 1023, -24)); else { uint32_t u; float f = ((float)(i / 64) + 0.5f) / 255.0f; memcpy(&u, &f, 4); u += i % 64; u -= 32; memcpy(&v, &u, 4); }
      double t = v > 1 ? 255 : v < 0 ? 0 : (double)v * 255; int up = (int)floor(t + 0.5), even = (int)nearbyint(t); e[0] += p[one + 4 * i] != up; e[1] += p[one + 4 * i] != even; pass += p[4 * i] != up; }
    printf("MODEL kernel: %u off halves up, %u off halves to even; pass: %u off halves up\n", e[0], e[1], pass); }
  if (no) printf("RESULT DIFFERENT %u pixels, by %d at most\n", no, most); else printf("RESULT PASS the same in every byte\n");
  return 0;
}
