// matpic: iOS's colour matrix, our own shader's form of it (capmat `all`), drawn by the VENDOR's Vulkan driver over a whole 780x1740 picture: the reference for our own job
// (matpic's README). One process, one submit: upload, the pass and the copy back in one command buffer. No retry.
//   captri dir=D path=0|1|2 out=FILE [check=0] [linear=1]       (runcap.py starts push/captri) D: tri.vert.spv, tri.frag.spv, before.bgra, mask.a8, pathN.b1, pathN.bgra (pvr/sh/genmatpic.py)
// The pass is as iOS's runtime makes it: vkCmdBeginRendering, three colours (BGRA8, RGBA16F, R32F), colour 0 loaded and read in place through an input attachment
// (VK_KHR_dynamic_rendering_local_read), colours 1 and 2 not written. One triangle over everything, no blending. The mask is sampled with nearest, or linear=1: the first run (matpic,
// 2026-12-24) had linear, which mixed a trace of the neighbour into the first column and row of every cell; there check=0 counts in each cell's inner 4x4 pixels alone, and judges
// nothing.
// With vastop.so loaded (as vadump_gfx.so) the driver's small buffers, the compiled programs among them, are written before the submit.
// check=0: pathN.bgra is not looked at, the picture is the result: every cell of 6x6 pixels must be of one colour (else RESULT FAIL, 5).
// Exit: 0 the picture is the expected one in every pixel; 5 it is not (RESULT FAIL); 124 the submit failed or its fence did not come within 2 s, at which runcap.py stops; 1 a call failed;
// 2 usage; 7 a feature is missing. Nothing was sent at 1 (but for the last calls, which say so), 2 and 7.
#include <vulkan/vulkan.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
enum { W = 780, H = 1740 };
static const char *DIR = ".";
static size_t load(const char *name, void *to, size_t most) {
  char p[512]; snprintf(p, sizeof p, "%s/%s", DIR, name); FILE *f = fopen(p, "rb"); if (!f) { printf("FAIL cannot open %s\n", p); exit(1); }
  size_t n = fread(to, 1, most, f); int more = fgetc(f) != EOF; fclose(f); if (more) { printf("FAIL %s is too long\n", p); exit(1); } return n; }
static VkPhysicalDevice pd; static VkDevice d;
__attribute__((weak)) void pvr_dump(void);
static uint32_t memtype(uint32_t bits, VkMemoryPropertyFlags want) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return i;
  printf("FAIL no memory type\n"); exit(1); }
static int mkbuf(VkDeviceSize size, VkBufferUsageFlags use, VkBuffer *b, void **p) {
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = use}; CK(vkCreateBuffer(d, &bc, 0, b)); VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, *b, &mr);
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = memtype(mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT)};
  VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, *b, m, 0)); CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, p)); return 0; }
static int mkimg(VkFormat f, VkImageUsageFlags use, VkComponentMapping c, VkImage *i, VkImageView *v) {
  VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = f, .extent = {W, H, 1}, .mipLevels = 1, .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = use};
  CK(vkCreateImage(d, &ii, 0, i)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, *i, &mr); VkDeviceMemory m;
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = memtype(mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)};
  CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindImageMemory(d, *i, m, 0));
  VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = *i, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = f, .components = c, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
  CK(vkCreateImageView(d, &vi, 0, v)); return 0; }
static void turn(VkCommandBuffer cb, VkImage i, VkImageLayout from, VkImageLayout to, VkPipelineStageFlags a, VkAccessFlags aa, VkPipelineStageFlags b, VkAccessFlags ba) {
  VkImageMemoryBarrier m = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = aa, .dstAccessMask = ba, .oldLayout = from, .newLayout = to, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
    .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = i, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}}; vkCmdPipelineBarrier(cb, a, b, 0, 0, 0, 0, 0, 1, &m); }

int main(int argc, char **argv) {
  setvbuf(stdout, 0, _IONBF, 0); int path = -1, check = 1, linear = 0; const char *out = 0;
  for (int i = 1; i < argc; i++) {
    if (!strncmp(argv[i], "dir=", 4)) DIR = argv[i] + 4; else if (!strncmp(argv[i], "path=", 5) && argv[i][5] >= '0' && argv[i][5] <= '2' && !argv[i][6]) path = argv[i][5] - '0';
    else if (!strcmp(argv[i], "check=0")) check = 0; else if (!strcmp(argv[i], "linear=1")) linear = 1; else if (!strncmp(argv[i], "out=", 4)) out = argv[i] + 4; else { printf("unknown option %s\n", argv[i]); return 2; } }
  if (path < 0 || !out) { printf("usage: matpic dir=D path=0|1|2 out=FILE\n"); return 2; }
  size_t whole = (size_t)W * H * 4; char name[32]; uint8_t b1[56], *want = malloc(whole); static uint32_t code[2][16384]; size_t len[2];
  snprintf(name, sizeof name, "path%d.b1", path); if (load(name, b1, sizeof b1) != sizeof b1) { printf("FAIL %s is short\n", name); return 1; }
  snprintf(name, sizeof name, "path%d.bgra", path); if (load(name, want, whole) != whole) { printf("FAIL %s is short\n", name); return 1; }
  len[0] = load("tri.vert.spv", code[0], sizeof code[0]); len[1] = load("tri.frag.spv", code[1], sizeof code[1]);

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3}; VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; vkEnumeratePhysicalDevices(in, &n, &pd); if (!n) { printf("FAIL no device\n"); return 7; }
  // The local read's structure is newer than the NDK's header.
  static struct { VkStructureType sType; void *pNext; VkBool32 localRead; } lr = {(VkStructureType)1000232000, 0, 0};
  VkPhysicalDeviceDynamicRenderingFeatures dr = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES, .pNext = &lr};
  VkPhysicalDeviceShaderFloat16Int8Features f16 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_FLOAT16_INT8_FEATURES, .pNext = &dr};
  VkPhysicalDevice16BitStorageFeatures s16 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES, .pNext = &f16};
  VkPhysicalDeviceFeatures2 fe = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &s16}; vkGetPhysicalDeviceFeatures2(pd, &fe);
  if (!lr.localRead || !dr.dynamicRendering || !f16.shaderFloat16 || !s16.uniformAndStorageBuffer16BitAccess || !fe.features.independentBlend) {
    printf("FAIL features: local read %u, dynamic rendering %u, float16 %u, 16-bit uniforms %u, independent blend %u\n", lr.localRead, dr.dynamicRendering, f16.shaderFloat16, s16.uniformAndStorageBuffer16BitAccess, fe.features.independentBlend); return 7; }
  VkPhysicalDeviceFeatures only = {.independentBlend = VK_TRUE}; f16.shaderInt8 = 0; s16.storageBuffer16BitAccess = 0; s16.storagePushConstant16 = 0; s16.storageInputOutput16 = 0;
  const char *ext[1] = {"VK_KHR_dynamic_rendering_local_read"}; float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &s16, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc, .enabledExtensionCount = 1, .ppEnabledExtensionNames = ext, .pEnabledFeatures = &only};
  CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  VkFormat fmt[3] = {VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R16G16B16A16_SFLOAT, VK_FORMAT_R32_SFLOAT}; VkImage img[3], mask; VkImageView view[3], mv; VkComponentMapping same = {0};
  if (mkimg(fmt[0], VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT, same, &img[0], &view[0])) return 1;
  for (int i = 1; i < 3; i++) if (mkimg(fmt[i], VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, same, &img[i], &view[i])) return 1;
  VkComponentMapping a8 = {VK_COMPONENT_SWIZZLE_ZERO, VK_COMPONENT_SWIZZLE_ZERO, VK_COMPONENT_SWIZZLE_ZERO, VK_COMPONENT_SWIZZLE_R};
  if (mkimg(VK_FORMAT_R8_UNORM, VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT, a8, &mask, &mv)) return 1;
  VkBuffer up, um, back, ub, bb; void *pu, *pm, *pb, *pc, *p2;
  if (mkbuf(whole, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &up, &pu) || mkbuf(W * H, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &um, &pm) || mkbuf(whole, VK_BUFFER_USAGE_TRANSFER_DST_BIT, &back, &pb)
      || mkbuf(256, VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT, &ub, &pc) || mkbuf(256, VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT, &bb, &p2)) return 1;
  if (load("before.bgra", pu, whole) != whole || load("mask.a8", pm, W * H) != W * H) { printf("FAIL a picture is short\n"); return 1; }
  // capmat's shader has the last two halves right behind the limit's: iOS's bytes 148 and 150 go to 44 and 46.
  memset(pc, 0, 256); memcpy(pc, b1, 44); memcpy((char *)pc + 44, b1 + 52, 4); memset(p2, 0, 256); memset(pb, 0x5a, whole);

  VkDescriptorSetLayoutBinding lb[4] = {{0, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, VK_SHADER_STAGE_FRAGMENT_BIT}, {2, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 1, VK_SHADER_STAGE_FRAGMENT_BIT},
    {3, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 1, VK_SHADER_STAGE_FRAGMENT_BIT}, {4, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 1, VK_SHADER_STAGE_FRAGMENT_BIT}};
  VkDescriptorSetLayoutCreateInfo slc = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 4, .pBindings = lb}; VkDescriptorSetLayout sl; CK(vkCreateDescriptorSetLayout(d, &slc, 0, &sl));
  VkDescriptorPoolSize ps[3] = {{VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1}, {VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 1}, {VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 2}};
  VkDescriptorPoolCreateInfo pci = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = 3, .pPoolSizes = ps}; VkDescriptorPool dp; CK(vkCreateDescriptorPool(d, &pci, 0, &dp));
  VkDescriptorSetAllocateInfo dsa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = dp, .descriptorSetCount = 1, .pSetLayouts = &sl}; VkDescriptorSet ds; CK(vkAllocateDescriptorSets(d, &dsa, &ds));
  VkSamplerCreateInfo sc = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = linear ? VK_FILTER_LINEAR : VK_FILTER_NEAREST, .minFilter = linear ? VK_FILTER_LINEAR : VK_FILTER_NEAREST, .addressModeU = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
    .addressModeV = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .addressModeW = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE}; VkSampler sm; CK(vkCreateSampler(d, &sc, 0, &sm));
  VkDescriptorImageInfo di[2] = {{sm, mv, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}, {0, view[0], VK_IMAGE_LAYOUT_GENERAL}}; VkDescriptorBufferInfo db[2] = {{ub, 0, 256}, {bb, 0, 256}}; VkWriteDescriptorSet w[4];
  for (int i = 0; i < 4; i++) w[i] = (VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds, .dstBinding = lb[i].binding, .descriptorCount = 1, .descriptorType = lb[i].descriptorType, .pImageInfo = i < 2 ? &di[i] : 0, .pBufferInfo = i < 2 ? 0 : &db[i - 2]};
  vkUpdateDescriptorSets(d, 4, w, 0, 0);
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &sl}; VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &plc, 0, &pl));

  VkPipelineShaderStageCreateInfo st[2];
  for (int i = 0; i < 2; i++) { VkShaderModuleCreateInfo smc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = len[i], .pCode = code[i]}; VkShaderModule mo; CK(vkCreateShaderModule(d, &smc, 0, &mo));
    st[i] = (VkPipelineShaderStageCreateInfo){VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = i ? VK_SHADER_STAGE_FRAGMENT_BIT : VK_SHADER_STAGE_VERTEX_BIT, .module = mo, .pName = "main"}; }
  VkPipelineVertexInputStateCreateInfo vis = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO};
  VkPipelineInputAssemblyStateCreateInfo ias = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
  VkViewport vp = {0, 0, W, H, 0, 1}; VkRect2D all = {{0, 0}, {W, H}}; VkPipelineViewportStateCreateInfo vps = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .pViewports = &vp, .scissorCount = 1, .pScissors = &all};
  VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .polygonMode = VK_POLYGON_MODE_FILL, .cullMode = VK_CULL_MODE_NONE, .lineWidth = 1};
  VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = VK_SAMPLE_COUNT_1_BIT};
  VkPipelineColorBlendAttachmentState cba[3] = {{.colorWriteMask = 0xf}}; VkPipelineColorBlendStateCreateInfo cbs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = 3, .pAttachments = cba};
  VkPipelineRenderingCreateInfo prc = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = 3, .pColorAttachmentFormats = fmt};
  VkGraphicsPipelineCreateInfo gpc = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .pNext = &prc, .stageCount = 2, .pStages = st, .pVertexInputState = &vis, .pInputAssemblyState = &ias, .pViewportState = &vps,
    .pRasterizationState = &rs, .pMultisampleState = &ms, .pColorBlendState = &cbs, .layout = pl}; VkPipeline pi; CK(vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &pi));

  VkCommandPoolCreateInfo cpc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cpc, 0, &cp));
  VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1}; VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &cai, &cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT}; CK(vkBeginCommandBuffer(cb, &bg));
  const VkImageLayout U = VK_IMAGE_LAYOUT_UNDEFINED, D = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, G = VK_IMAGE_LAYOUT_GENERAL; const VkAccessFlags TW = VK_ACCESS_TRANSFER_WRITE_BIT;
  const VkPipelineStageFlags TOP = VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, TR = VK_PIPELINE_STAGE_TRANSFER_BIT, FS = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, CO = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
  const VkAccessFlags CA = VK_ACCESS_COLOR_ATTACHMENT_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
  VkBufferImageCopy bic = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {W, H, 1}};
  turn(cb, img[0], U, D, TOP, 0, TR, TW); turn(cb, mask, U, D, TOP, 0, TR, TW); vkCmdCopyBufferToImage(cb, up, img[0], D, 1, &bic); vkCmdCopyBufferToImage(cb, um, mask, D, 1, &bic);
  turn(cb, img[0], D, G, TR, TW, FS | CO, CA | VK_ACCESS_INPUT_ATTACHMENT_READ_BIT); turn(cb, mask, D, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, TR, TW, FS, VK_ACCESS_SHADER_READ_BIT);
  for (int i = 1; i < 3; i++) turn(cb, img[i], U, G, TOP, 0, CO, CA);
  PFN_vkCmdBeginRendering begin = (PFN_vkCmdBeginRendering)vkGetDeviceProcAddr(d, "vkCmdBeginRendering"); PFN_vkCmdEndRendering end = (PFN_vkCmdEndRendering)vkGetDeviceProcAddr(d, "vkCmdEndRendering");
  if (!begin || !end) { printf("FAIL no vkCmdBeginRendering\n"); return 7; }
  VkRenderingAttachmentInfo ra[3]; for (int i = 0; i < 3; i++) ra[i] = (VkRenderingAttachmentInfo){VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = view[i], .imageLayout = G,
    .loadOp = i ? VK_ATTACHMENT_LOAD_OP_CLEAR : VK_ATTACHMENT_LOAD_OP_LOAD, .storeOp = i ? VK_ATTACHMENT_STORE_OP_DONT_CARE : VK_ATTACHMENT_STORE_OP_STORE};
  VkRenderingInfo ri = {VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = all, .layerCount = 1, .colorAttachmentCount = 3, .pColorAttachments = ra};
  begin(cb, &ri); vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_GRAPHICS, pi); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_GRAPHICS, pl, 0, 1, &ds, 0, 0); vkCmdDraw(cb, 3, 1, 0, 0); end(cb);
  turn(cb, img[0], G, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, CO, CA, TR, VK_ACCESS_TRANSFER_READ_BIT); vkCmdCopyImageToBuffer(cb, img[0], VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, back, 1, &bic);
  VkBufferMemoryBarrier hb = {VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, .srcAccessMask = TW, .dstAccessMask = VK_ACCESS_HOST_READ_BIT, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .buffer = back, .size = VK_WHOLE_SIZE};
  vkCmdPipelineBarrier(cb, TR, VK_PIPELINE_STAGE_HOST_BIT, 0, 0, 0, 1, &hb, 0, 0); CK(vkEndCommandBuffer(cb));
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence f; CK(vkCreateFence(d, &fci, 0, &f)); VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb};
  if (pvr_dump) { setenv("VASTOP_MOST", "262144", 1); pvr_dump(); printf("DUMP written\n"); }
  printf("path %d: SUBMIT%s\n", path, linear ? " linear" : ""); VkResult r = vkQueueSubmit(q, 1, &si, f); if (r) { printf("FAIL submit %d\n", r); _exit(124); }
  r = vkWaitForFences(d, 1, &f, VK_TRUE, 2000000000ull); if (r) { printf("path %d: HANG: the fence did not come (%d)\n", path, r); _exit(124); }

  FILE *o = fopen(out, "wb"); if (!o || fwrite(pb, 1, whole, o) != whole || fclose(o)) { printf("FAIL cannot write %s (after the submit)\n", out); return 1; }
  const uint32_t *g = pb, *e = (const uint32_t *)want, *b = pu; uint32_t bad = 0, still = 0; int most = 0;
  if (!check) { for (uint32_t i = 0; i < W * H; i++) { uint32_t x = i % W, y = i / W, in = !linear || (x % 6 % 5 && y % 6 % 5); bad += in && g[i] != g[(y / 6 * 6 + 2) * W + x / 6 * 6 + 2]; still += g[i] == b[i]; }
    if (linear) { printf("path %d linear, for information: %u inner pixels are not of their cell's colour; %u as before\nRESULT INFORMATION\n", path, bad, still); return 0; }
    printf("path %d: %u pixels are not of their cell's colour; %u as before\nRESULT %s ok=%u bad=%u\n", path, bad, still, bad ? "FAIL" : "PASS", W * H - bad, bad); return bad ? 5 : 0; }
  for (uint32_t i = 0; i < W * H; i++) { still += g[i] == b[i]; if (g[i] == e[i]) continue; if (bad++ < 8) printf("x=%u y=%u is %08x, expected %08x, was %08x\n", i % W, i / W, g[i], e[i], b[i]);
    for (int k = 0; k < 32; k += 8) { int x = abs((int)(g[i] >> k & 255) - (int)(e[i] >> k & 255)); if (x > most) most = x; } }
  printf("path %d: %s: %u of %u pixels differ from the expected picture, by at most %d; %u as before\n", path, bad ? "DIFFERENT" : "EQUAL", bad, W * H, most, still);
  printf("RESULT %s ok=%u bad=%u\n", bad ? "FAIL" : "PASS", W * H - bad, bad); return bad ? 5 : 0; }
