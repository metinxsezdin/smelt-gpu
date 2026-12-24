// inplacepic: iOS's copy of the picture into colour 1 and its rounded shape over it (4d2ac5, 3f294e), our own shaders' forms of them (capkeep cp_k1, rr_k1), drawn by the VENDOR's Vulkan driver in
// one pass over a whole 780x1740 picture, with a new picture in between: the reference for our own job (geninplace.py's README). One process, one submit. No retry.
//   captri dir=D out=FILE       (runcap.py starts push/captri) D: quad.vert.spv, copy.frag.spv, quad.frag.spv, shape.frag.spv, before.bgra, between.bgra, blocks.bin, draws.txt
//   draws.txt: a line for each draw: copy|quad|shape  scissor x y w h  uv at the top left corner of the target, at the bottom right one (four floats as hex bits)  number of its block in blocks.bin
//   blocks.bin: for each draw 512 bytes, of which the first 272 are iOS's buffer 1
// The pass is as iOS's runtime makes it: vkCmdBeginRendering, colours BGRA8, RGBA16F, R32F; colour 0 loaded, colours 0 and 1 read in place (VK_KHR_dynamic_rendering_local_read), a barrier by region
// before each draw. Every draw is the same quad of six indices over the whole target, cut by its scissor. No blending; nearest sampler.
// With vastop.so loaded (as vadump_gfx.so) the driver's small buffers, the compiled programs among them, are written before the submit.
// Exit: 0 done (RESULT PASS, which says nothing of the picture); 124 the submit failed or its fence did not come within 2 s, at which runcap.py stops; 1 a call failed; 2 usage; 7 a feature is missing.
// Nothing was sent at 1 (but for the last calls, which say so), 2 and 7.
#include <vulkan/vulkan.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
enum { W = 780, H = 1740, MOST = 17, BLOCK = 512 };
static const char *DIR = "."; static VkPhysicalDevice pd; static VkDevice d;
__attribute__((weak)) void pvr_dump(void);
static size_t load(const char *name, void *to, size_t most) {
  char p[512]; snprintf(p, sizeof p, "%s/%s", DIR, name); FILE *f = fopen(p, "rb"); if (!f) { printf("FAIL cannot open %s\n", p); exit(1); }
  size_t n = fread(to, 1, most, f); int more = fgetc(f) != EOF; fclose(f); if (more) { printf("FAIL %s is too long\n", p); exit(1); } return n; }
static uint32_t memtype(uint32_t bits, VkMemoryPropertyFlags want) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return i;
  printf("FAIL no memory type\n"); exit(1); }
static int mkbuf(VkDeviceSize size, VkBufferUsageFlags use, VkBuffer *b, void **p) {
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = use}; CK(vkCreateBuffer(d, &bc, 0, b)); VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, *b, &mr);
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = memtype(mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT)};
  VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, *b, m, 0)); CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, p)); return 0; }
static int mkimg(VkFormat f, VkImageUsageFlags use, VkImage *i, VkImageView *v) {
  VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = f, .extent = {W, H, 1}, .mipLevels = 1, .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = use};
  CK(vkCreateImage(d, &ii, 0, i)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, *i, &mr); VkDeviceMemory m;
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = memtype(mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)};
  CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindImageMemory(d, *i, m, 0));
  VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = *i, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = f, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
  CK(vkCreateImageView(d, &vi, 0, v)); return 0; }
static void turn(VkCommandBuffer cb, VkImage i, VkImageLayout from, VkImageLayout to, VkPipelineStageFlags a, VkAccessFlags aa, VkPipelineStageFlags b, VkAccessFlags ba) {
  VkImageMemoryBarrier m = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = aa, .dstAccessMask = ba, .oldLayout = from, .newLayout = to, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
    .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = i, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}}; vkCmdPipelineBarrier(cb, a, b, 0, 0, 0, 0, 0, 1, &m); }

static struct { int kind; VkRect2D cut; uint32_t uv[4], block; } D[MOST];
static uint32_t nd;
static int draws(void) {
  static char text[8192]; text[load("draws.txt", text, sizeof text - 1)] = 0; static const char *const KIND[3] = {"copy", "quad", "shape"};
  for (char *s = 0, *l = strtok_r(text, "\n", &s); l; l = strtok_r(0, "\n", &s)) {
    char k[16]; unsigned x, y, w, h; if (nd == MOST) { printf("FAIL too many draws\n"); return 1; }
    if (sscanf(l, "%15s %u %u %u %u %x %x %x %x %u", k, &x, &y, &w, &h, &D[nd].uv[0], &D[nd].uv[1], &D[nd].uv[2], &D[nd].uv[3], &D[nd].block) != 10 || x + w > W || y + h > H || D[nd].block >= MOST) { printf("FAIL draws.txt: %s\n", l); return 1; }
    for (D[nd].kind = 0; D[nd].kind < 3 && strcmp(k, KIND[D[nd].kind]);) D[nd].kind++;
    if (D[nd].kind == 3) { printf("FAIL draws.txt: %s\n", l); return 1; }
    D[nd++].cut = (VkRect2D){{(int32_t)x, (int32_t)y}, {w, h}}; }
  return !nd; }

int main(int argc, char **argv) {
  setvbuf(stdout, 0, _IONBF, 0); const char *out = 0;
  for (int i = 1; i < argc; i++) { if (!strncmp(argv[i], "dir=", 4)) DIR = argv[i] + 4; else if (!strncmp(argv[i], "out=", 4)) out = argv[i] + 4; else { printf("unknown option %s\n", argv[i]); return 2; } }
  if (!out) { printf("usage: inplacepic dir=D out=FILE\n"); return 2; }
  if (draws()) return 1;
  size_t whole = (size_t)W * H * 4; static uint32_t code[4][16384]; size_t len[4]; static const char *const FILES[4] = {"copy.frag.spv", "quad.frag.spv", "shape.frag.spv", "quad.vert.spv"};
  for (int i = 0; i < 4; i++) len[i] = load(FILES[i], code[i], sizeof code[i]);

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3}; VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; vkEnumeratePhysicalDevices(in, &n, &pd); if (!n) { printf("FAIL no device\n"); return 7; }
  // The local read's structure is newer than the NDK's header.
  static struct { VkStructureType sType; void *pNext; VkBool32 localRead; } lr = {(VkStructureType)1000232000, 0, 0};
  VkPhysicalDeviceDynamicRenderingFeatures dr = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES, .pNext = &lr};
  VkPhysicalDeviceShaderFloat16Int8Features f16 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_FLOAT16_INT8_FEATURES, .pNext = &dr};
  VkPhysicalDevice16BitStorageFeatures s16 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES, .pNext = &f16};
  VkPhysicalDeviceFeatures2 fe = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &s16}; vkGetPhysicalDeviceFeatures2(pd, &fe); VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp);
  uint32_t step = (uint32_t)pp.limits.minUniformBufferOffsetAlignment;
  if (!lr.localRead || !dr.dynamicRendering || !f16.shaderFloat16 || !s16.uniformAndStorageBuffer16BitAccess || !fe.features.independentBlend || BLOCK % step) {
    printf("FAIL features: local read %u, dynamic rendering %u, float16 %u, 16-bit uniforms %u, independent blend %u, uniform offsets of %u\n", lr.localRead, dr.dynamicRendering, f16.shaderFloat16, s16.uniformAndStorageBuffer16BitAccess, fe.features.independentBlend, step); return 7; }
  VkPhysicalDeviceFeatures only = {.independentBlend = VK_TRUE}; f16.shaderInt8 = 0; s16.storageBuffer16BitAccess = 0; s16.storagePushConstant16 = 0; s16.storageInputOutput16 = 0;
  const char *ext[1] = {"VK_KHR_dynamic_rendering_local_read"}; float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &s16, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc, .enabledExtensionCount = 1, .ppEnabledExtensionNames = ext, .pEnabledFeatures = &only};
  CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  VkFormat fmt[3] = {VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R16G16B16A16_SFLOAT, VK_FORMAT_R32_SFLOAT}; VkImage img[3], tex; VkImageView view[3], tv; const VkImageUsageFlags CI = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT;
  if (mkimg(fmt[0], CI | VK_IMAGE_USAGE_TRANSFER_SRC_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT, &img[0], &view[0]) || mkimg(fmt[1], CI, &img[1], &view[1]) || mkimg(fmt[2], VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, &img[2], &view[2])
      || mkimg(fmt[0], VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT, &tex, &tv)) return 1;
  VkBuffer up, ut, back, ub, ib; void *pu, *pt, *pb, *pc, *px;
  if (mkbuf(whole, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &up, &pu) || mkbuf(whole, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &ut, &pt) || mkbuf(whole, VK_BUFFER_USAGE_TRANSFER_DST_BIT, &back, &pb)
      || mkbuf(MOST * BLOCK, VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT, &ub, &pc) || mkbuf(12, VK_BUFFER_USAGE_INDEX_BUFFER_BIT, &ib, &px)) return 1;
  if (load("before.bgra", pu, whole) != whole || load("between.bgra", pt, whole) != whole) { printf("FAIL a picture is short\n"); return 1; }
  memset(pc, 0, MOST * BLOCK); if (load("blocks.bin", pc, MOST * BLOCK) != nd * BLOCK) { printf("FAIL blocks.bin is not of these draws\n"); return 1; }
  static const uint16_t SIX[6] = {0, 1, 2, 2, 1, 3}; memcpy(px, SIX, sizeof SIX); memset(pb, 0x5a, whole);

  const VkShaderStageFlags FRAG = VK_SHADER_STAGE_FRAGMENT_BIT;
  VkDescriptorSetLayoutBinding lb[4] = {{0, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, FRAG, 0}, {2, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 1, FRAG, 0}, {5, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 1, FRAG, 0}, {3, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC, 1, FRAG, 0}};
  VkDescriptorSetLayoutCreateInfo slc = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 4, .pBindings = lb}; VkDescriptorSetLayout sl; CK(vkCreateDescriptorSetLayout(d, &slc, 0, &sl));
  VkDescriptorPoolSize ps[3] = {{VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1}, {VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 2}, {VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC, 1}};
  VkDescriptorPoolCreateInfo pci = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = 3, .pPoolSizes = ps}; VkDescriptorPool dp; CK(vkCreateDescriptorPool(d, &pci, 0, &dp));
  VkDescriptorSetAllocateInfo dsa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = dp, .descriptorSetCount = 1, .pSetLayouts = &sl}; VkDescriptorSet ds; CK(vkAllocateDescriptorSets(d, &dsa, &ds));
  VkSamplerCreateInfo sc = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = VK_FILTER_NEAREST, .minFilter = VK_FILTER_NEAREST, .addressModeU = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .addressModeV = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
    .addressModeW = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE}; VkSampler sm; CK(vkCreateSampler(d, &sc, 0, &sm));
  const VkImageLayout U = VK_IMAGE_LAYOUT_UNDEFINED, TD = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, TS = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, GE = VK_IMAGE_LAYOUT_GENERAL, RO = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
  VkDescriptorImageInfo di[3] = {{sm, tv, RO}, {0, view[0], GE}, {0, view[1], GE}}; VkDescriptorBufferInfo db = {ub, 0, 272}; VkWriteDescriptorSet w[4];
  for (int i = 0; i < 4; i++) w[i] = (VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds, .dstBinding = lb[i].binding, .descriptorCount = 1, .descriptorType = lb[i].descriptorType, .pImageInfo = i < 3 ? &di[i] : 0, .pBufferInfo = i < 3 ? 0 : &db};
  vkUpdateDescriptorSets(d, 4, w, 0, 0); VkPushConstantRange pcr = {VK_SHADER_STAGE_VERTEX_BIT, 0, 16};
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &sl, .pushConstantRangeCount = 1, .pPushConstantRanges = &pcr}; VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &plc, 0, &pl));
  VkShaderModule mo[4]; for (int i = 0; i < 4; i++) { VkShaderModuleCreateInfo smc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = len[i], .pCode = code[i]}; CK(vkCreateShaderModule(d, &smc, 0, &mo[i])); }
  VkPipelineVertexInputStateCreateInfo vis = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO};
  VkPipelineInputAssemblyStateCreateInfo ias = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
  VkViewport vp = {0, 0, W, H, 0, 1}; VkRect2D all = {{0, 0}, {W, H}}; VkPipelineViewportStateCreateInfo vps = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .pViewports = &vp, .scissorCount = 1};
  VkDynamicState dy = VK_DYNAMIC_STATE_SCISSOR; VkPipelineDynamicStateCreateInfo dys = {VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, .dynamicStateCount = 1, .pDynamicStates = &dy};
  VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .polygonMode = VK_POLYGON_MODE_FILL, .cullMode = VK_CULL_MODE_NONE, .lineWidth = 1};
  VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = VK_SAMPLE_COUNT_1_BIT};
  VkPipelineRenderingCreateInfo prc = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = 3, .pColorAttachmentFormats = fmt}; VkPipeline pi[3];
  for (int i = 0; i < 3; i++) {
    VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = mo[3], .pName = "main"}, {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = FRAG, .module = mo[i], .pName = "main"}};
    // the copy writes colour 1 alone, the others colour 0 alone
    VkPipelineColorBlendAttachmentState cba[3] = {{.colorWriteMask = i ? 0xf : 0}, {.colorWriteMask = i ? 0 : 0xf}, {0}}; VkPipelineColorBlendStateCreateInfo cbs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = 3, .pAttachments = cba};
    VkGraphicsPipelineCreateInfo gpc = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .pNext = &prc, .stageCount = 2, .pStages = st, .pVertexInputState = &vis, .pInputAssemblyState = &ias, .pViewportState = &vps,
      .pRasterizationState = &rs, .pMultisampleState = &ms, .pColorBlendState = &cbs, .pDynamicState = &dys, .layout = pl}; CK(vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &pi[i])); }

  VkCommandPoolCreateInfo cpc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cpc, 0, &cp));
  VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1}; VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &cai, &cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT}; CK(vkBeginCommandBuffer(cb, &bg));
  const VkPipelineStageFlags TOP = VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, TR = VK_PIPELINE_STAGE_TRANSFER_BIT, FS = VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, CO = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
  const VkAccessFlags TW = VK_ACCESS_TRANSFER_WRITE_BIT, CA = VK_ACCESS_COLOR_ATTACHMENT_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT;
  VkBufferImageCopy bic = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {W, H, 1}};
  turn(cb, img[0], U, TD, TOP, 0, TR, TW); turn(cb, tex, U, TD, TOP, 0, TR, TW); vkCmdCopyBufferToImage(cb, up, img[0], TD, 1, &bic); vkCmdCopyBufferToImage(cb, ut, tex, TD, 1, &bic);
  turn(cb, img[0], TD, GE, TR, TW, FS | CO, CA | VK_ACCESS_INPUT_ATTACHMENT_READ_BIT); turn(cb, tex, TD, RO, TR, TW, FS, VK_ACCESS_SHADER_READ_BIT);
  for (int i = 1; i < 3; i++) turn(cb, img[i], U, GE, TOP, 0, CO, CA);
  PFN_vkCmdBeginRendering begin = (PFN_vkCmdBeginRendering)vkGetDeviceProcAddr(d, "vkCmdBeginRendering"); PFN_vkCmdEndRendering end = (PFN_vkCmdEndRendering)vkGetDeviceProcAddr(d, "vkCmdEndRendering");
  if (!begin || !end) { printf("FAIL no vkCmdBeginRendering\n"); return 7; }
  VkRenderingAttachmentInfo ra[3]; for (int i = 0; i < 3; i++) ra[i] = (VkRenderingAttachmentInfo){VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = view[i], .imageLayout = GE,
    .loadOp = i ? VK_ATTACHMENT_LOAD_OP_CLEAR : VK_ATTACHMENT_LOAD_OP_LOAD, .storeOp = i ? VK_ATTACHMENT_STORE_OP_DONT_CARE : VK_ATTACHMENT_STORE_OP_STORE};
  VkRenderingInfo ri = {VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = all, .layerCount = 1, .colorAttachmentCount = 3, .pColorAttachments = ra}; begin(cb, &ri); vkCmdBindIndexBuffer(cb, ib, 0, VK_INDEX_TYPE_UINT16);
  for (uint32_t i = 0; i < nd; i++) {
    // What earlier draws wrote is read in place.
    VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, .dstAccessMask = VK_ACCESS_INPUT_ATTACHMENT_READ_BIT};
    if (i) vkCmdPipelineBarrier(cb, CO, FS, VK_DEPENDENCY_BY_REGION_BIT, 1, &mb, 0, 0, 0, 0);
    uint32_t off = D[i].block * BLOCK; vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_GRAPHICS, pi[D[i].kind]); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_GRAPHICS, pl, 0, 1, &ds, 1, &off);
    vkCmdSetScissor(cb, 0, 1, &D[i].cut); vkCmdPushConstants(cb, pl, VK_SHADER_STAGE_VERTEX_BIT, 0, 16, D[i].uv); vkCmdDrawIndexed(cb, 6, 1, 0, 0, 0); }
  end(cb); turn(cb, img[0], GE, TS, CO, CA, TR, VK_ACCESS_TRANSFER_READ_BIT); vkCmdCopyImageToBuffer(cb, img[0], TS, back, 1, &bic);
  VkBufferMemoryBarrier hb = {VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, .srcAccessMask = TW, .dstAccessMask = VK_ACCESS_HOST_READ_BIT, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .buffer = back, .size = VK_WHOLE_SIZE};
  vkCmdPipelineBarrier(cb, TR, VK_PIPELINE_STAGE_HOST_BIT, 0, 0, 0, 1, &hb, 0, 0); CK(vkEndCommandBuffer(cb));
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence f; CK(vkCreateFence(d, &fci, 0, &f)); VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb};
  if (pvr_dump) { setenv("VASTOP_MOST", "262144", 1); pvr_dump(); printf("DUMP written\n"); }
  printf("%u draws: SUBMIT\n", nd); VkResult r = vkQueueSubmit(q, 1, &si, f); if (r) { printf("FAIL submit %d\n", r); _exit(124); }
  r = vkWaitForFences(d, 1, &f, VK_TRUE, 2000000000ull); if (r) { printf("HANG: the fence did not come (%d)\n", r); _exit(124); }

  FILE *o = fopen(out, "wb"); if (!o || fwrite(pb, 1, whole, o) != whole || fclose(o)) { printf("FAIL cannot write %s (after the submit)\n", out); return 1; }
  uint32_t still = 0; for (size_t i = 0; i < W * H; i++) still += ((uint32_t *)pb)[i] == ((uint32_t *)pt)[i];
  printf("%u of %u pixels are the picture in between\nRESULT PASS\n", still, W * H); return 0; }
