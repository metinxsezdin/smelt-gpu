// captri: one offscreen render (triangle) through the VENDOR Vulkan driver, for capturing the render submit
// (130.10 RGXKickTA3D2) with fulllog_gfx.c / vadump_gfx.c. No window, no swapchain.
//
//   captri [colour=0xff0000ff] [pos=0] [size=32] [width=] [height=] [tris=1] [vb=0] [depth=0] [clear=0]
//          [tiling=optimal] [format=rgba8] [storage=0] [mutable=0] [host=0] [dir=.]
//
//   colour  expected pixel word in memory (R8G8B8A8_UNORM, little-endian: 0xAABBGGRR). Default opaque red.
//   pos     base triangle: 0 centred, 1 top-left quadrant, 2 whole target (one oversized triangle), 3 right half
//   size    target is size x size pixels (default 32); width= / height= set one side (any order with size)
//   tris    number of triangles in one draw; triangle t is the base triangle squeezed into horizontal band t
//   vb      0: positions from gl_VertexIndex (tri.vert); 1: from a vertex buffer (tri_vb.vert)
//   depth   1: adds a depth attachment (cleared to 1.0, test LESS, write on; z = 0.5 everywhere)
//   clear   1: render pass with its clear only, no pipeline bound, no draw
//   dir     folder holding tri.vert.spv, tri_vb.vert.spv, tri.frag.spv
//   Colour target variants (to make the vendor choose another layout or switch compression off):
//   tiling  optimal (default) or linear (VK_IMAGE_TILING_LINEAR; fails cleanly if the format cannot be a linear attachment)
//   format  rgba8 (default, R8G8B8A8_UNORM) or bgra8 (B8G8R8A8_UNORM). `colour` stays the R,G,B,A bytes the shader
//           writes; for bgra8 the expected memory word has R and B exchanged (clear word 0xff000040)
//   storage 1: adds VK_IMAGE_USAGE_STORAGE_BIT
//   mutable 1: adds VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT
//   host    1: host-visible memory for the colour image (needs tiling=linear); also prints the pixels read straight
//           from the image memory next to the copied ones
// For every run: prints IMAGE (memory size, alignment, memory type) and, for linear images, LAYOUT (offset, rowPitch).
//
// Submit 1 holds the render pass only (the draw is alone in its submit). We wait on its fence, then submit 2
// copies the image to a host-visible buffer. Pixels are checked against the coverage computed here: a pixel
// whose centre is at least 0.5 px inside a triangle must be `colour`, one at least 0.5 px outside every
// triangle must be the clear colour 0xff400000 (B = 0x40, A = 0xff); pixels on edges are not checked.
// Prints a character map for size <= 64 ('#' colour, '.' clear, '?' other) and a RESULT line.
#include <vulkan/vulkan.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define CLEAR_WORD 0xff400000u

static uint32_t COLOUR = 0xff0000ffu, POS = 0, W = 32, H = 32, TRIS = 1, VB = 0, DEPTH = 0, CLEARONLY = 0;
static uint32_t LINEAR = 0, BGRA = 0, STORAGE = 0, MUTABLE = 0, HOST = 0;
static uint32_t swaprb(uint32_t w) { return (w & 0xff00ff00u) | (w >> 16 & 0xff) | (w & 0xff) << 16; }
static const char *DIR = ".";
static const float BASE[4][6] = {
  {-0.5f, 0.5f, 0.5f, 0.5f, 0.0f, -0.5f},   // centred (Vulkan NDC: y = -1 is the top row)
  {-1.0f, -1.0f, 0.0f, -1.0f, -1.0f, 0.0f}, // top-left quadrant
  {-1.0f, -1.0f, 3.0f, -1.0f, -1.0f, 3.0f}, // covers the whole target
  {0.0f, -1.0f, 1.0f, -1.0f, 1.0f, 1.0f},   // right half, upper-right triangle
};

// Same banding formula as tri.vert.
static void vertex(uint32_t t, int k, float *x, float *y) {
  *x = BASE[POS][2 * k]; *y = ((BASE[POS][2 * k + 1] + 1.0f) * 0.5f + (float)t) / (float)TRIS * 2.0f - 1.0f;
}

// 1 = surely covered, 0 = surely not, -1 = on an edge (not checked).
static int covered(float px, float py) {
  int any_edge = 0;
  for (uint32_t t = 0; t < TRIS; t++) {
    float vx[3], vy[3];
    for (int k = 0; k < 3; k++) { vertex(t, k, &vx[k], &vy[k]); vx[k] = (vx[k] + 1) * 0.5f * W; vy[k] = (vy[k] + 1) * 0.5f * H; }
    float area = (vx[1] - vx[0]) * (vy[2] - vy[0]) - (vy[1] - vy[0]) * (vx[2] - vx[0]);
    float s = area > 0 ? 1.0f : -1.0f, dmin = 1e9f;
    for (int k = 0; k < 3; k++) {
      int j = (k + 1) % 3; float ex = vx[j] - vx[k], ey = vy[j] - vy[k], len = sqrtf(ex * ex + ey * ey);
      float d = s * (ex * (py - vy[k]) - ey * (px - vx[k])) / len; if (d < dmin) dmin = d;
    }
    if (dmin >= 0.5f) return 1;
    if (dmin > -0.5f) any_edge = 1;
  }
  return any_edge ? -1 : 0;
}

static int load(const char *name, uint32_t **code, size_t *len) {
  char p[512]; snprintf(p, sizeof p, "%s/%s", DIR, name); FILE *f = fopen(p, "rb");
  if (!f) { printf("FAIL cannot open %s\n", p); return 1; }
  static uint32_t buf[3][16384]; static int used; if (used >= 3) { fclose(f); return 1; }
  *code = buf[used++]; *len = fread(*code, 1, sizeof buf[0], f); fclose(f); return *len == 0;
}

static int memtype(VkPhysicalDevice pd, uint32_t bits, VkMemoryPropertyFlags want) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return (int)i;
  return -1;
}

int main(int argc, char **argv) {
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='); if (!e) { printf("usage: see the comment at the top of captri.c\n"); return 2; }
    *e++ = 0; uint32_t v = strtoul(e, 0, 0);
    if (!strcmp(argv[i], "colour")) COLOUR = v; else if (!strcmp(argv[i], "pos")) POS = v; else if (!strcmp(argv[i], "size")) W = H = v;
    else if (!strcmp(argv[i], "width")) W = v; else if (!strcmp(argv[i], "height")) H = v;
    else if (!strcmp(argv[i], "tiling")) { if (!strcmp(e, "linear")) LINEAR = 1; else if (!strcmp(e, "optimal")) LINEAR = 0; else { printf("bad tiling\n"); return 2; } }
    else if (!strcmp(argv[i], "format")) { if (!strcmp(e, "bgra8")) BGRA = 1; else if (!strcmp(e, "rgba8")) BGRA = 0; else { printf("bad format\n"); return 2; } }
    else if (!strcmp(argv[i], "storage")) STORAGE = v; else if (!strcmp(argv[i], "mutable")) MUTABLE = v; else if (!strcmp(argv[i], "host")) HOST = v;
    else if (!strcmp(argv[i], "tris")) TRIS = v; else if (!strcmp(argv[i], "vb")) VB = v; else if (!strcmp(argv[i], "depth")) DEPTH = v;
    else if (!strcmp(argv[i], "clear")) CLEARONLY = v; else if (!strcmp(argv[i], "dir")) DIR = e;
    else { printf("unknown option %s\n", argv[i]); return 2; }
  }
  if (POS > 3 || W < 1 || W > 4096 || H < 1 || H > 4096 || TRIS < 1 || TRIS > 1000 || STORAGE > 1 || MUTABLE > 1 || HOST > 1) { printf("bad option value\n"); return 2; }
  if (HOST && !LINEAR) { printf("host=1 needs tiling=linear\n"); return 2; }
  // Expected words in memory: `colour` and the clear colour are R,G,B,A bytes; BGRA stores B,G,R,A.
  const uint32_t want_colour = BGRA ? swaprb(COLOUR) : COLOUR, want_clear = BGRA ? swaprb(CLEAR_WORD) : CLEAR_WORD;
  if (W == H) printf("CONFIG colour=0x%08x pos=%u size=%u tris=%u vb=%u depth=%u clear=%u", COLOUR, POS, W, TRIS, VB, DEPTH, CLEARONLY);
  else printf("CONFIG colour=0x%08x pos=%u width=%u height=%u tris=%u vb=%u depth=%u clear=%u", COLOUR, POS, W, H, TRIS, VB, DEPTH, CLEARONLY);
  if (LINEAR || BGRA || STORAGE || MUTABLE || HOST) printf(" tiling=%s format=%s storage=%u mutable=%u host=%u", LINEAR ? "linear" : "optimal", BGRA ? "bgra8" : "rgba8", STORAGE, MUTABLE, HOST);
  printf("\n");

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_1};
  VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd);
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc};
  VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  // Colour target (and depth): device-local images.
  VkFormat cf = BGRA ? VK_FORMAT_B8G8R8A8_UNORM : VK_FORMAT_R8G8B8A8_UNORM, df = VK_FORMAT_UNDEFINED;
  if (LINEAR || BGRA || STORAGE || MUTABLE || HOST) { // checks only for the variants, so the default run makes the same calls as before
    VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(pd, cf, &fp);
    VkFormatFeatureFlags have = LINEAR ? fp.linearTilingFeatures : fp.optimalTilingFeatures;
    VkFormatFeatureFlags need = VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT | VK_FORMAT_FEATURE_TRANSFER_SRC_BIT | (STORAGE ? VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT : 0);
    printf("FORMAT %d features 0x%x (needed 0x%x)\n", cf, have, need);
    if ((have & need) != need) { printf("FAIL colour format/tiling lacks features 0x%x\n", need & ~have); return 1; }
    VkImageFormatProperties ifp;
    VkResult fr = vkGetPhysicalDeviceImageFormatProperties(pd, cf, VK_IMAGE_TYPE_2D, LINEAR ? VK_IMAGE_TILING_LINEAR : VK_IMAGE_TILING_OPTIMAL,
      VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT | (STORAGE ? VK_IMAGE_USAGE_STORAGE_BIT : 0), MUTABLE ? VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT : 0, &ifp);
    if (fr) { printf("FAIL image format not supported (%d)\n", fr); return 1; }
    if (W > ifp.maxExtent.width || H > ifp.maxExtent.height) { printf("FAIL size above maxExtent %ux%u\n", ifp.maxExtent.width, ifp.maxExtent.height); return 1; }
  }
  if (DEPTH) {
    VkFormat cand[2] = {VK_FORMAT_D16_UNORM, VK_FORMAT_D32_SFLOAT};
    for (int i = 0; i < 2 && df == VK_FORMAT_UNDEFINED; i++) { VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(pd, cand[i], &fp);
      if (fp.optimalTilingFeatures & VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT) df = cand[i]; }
    if (df == VK_FORMAT_UNDEFINED) { printf("FAIL no depth format\n"); return 1; }
    printf("DEPTH format %d\n", df);
  }
  VkImage img[2]; VkImageView view[2]; VkDeviceMemory imem[2]; VkDeviceSize lin_offset = 0, lin_pitch = 0;
  for (uint32_t i = 0; i < 1 + DEPTH; i++) {
    VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .flags = !i && MUTABLE ? VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT : 0,
      .imageType = VK_IMAGE_TYPE_2D, .format = i ? df : cf,
      .extent = {W, H, 1}, .mipLevels = 1, .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT,
      .tiling = !i && LINEAR ? VK_IMAGE_TILING_LINEAR : VK_IMAGE_TILING_OPTIMAL,
      .usage = i ? VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT
                 : (VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT | (STORAGE ? VK_IMAGE_USAGE_STORAGE_BIT : 0)),
      .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED};
    CK(vkCreateImage(d, &ii, 0, &img[i])); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, img[i], &mr);
    VkMemoryPropertyFlags want = !i && HOST ? VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT : VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT;
    int mt = memtype(pd, mr.memoryTypeBits, want);
    if (mt < 0 && !i && HOST) { printf("FAIL no host-visible memory type for the colour image (bits 0x%x)\n", mr.memoryTypeBits); return 1; }
    if (mt < 0) mt = memtype(pd, mr.memoryTypeBits, 0);
    printf("IMAGE %u size 0x%llx align 0x%llx memtypes 0x%x type %d\n", i, (unsigned long long)mr.size, (unsigned long long)mr.alignment, mr.memoryTypeBits, mt);
    if (!i && LINEAR) {
      VkImageSubresource isr = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0}; VkSubresourceLayout sl; vkGetImageSubresourceLayout(d, img[i], &isr, &sl);
      printf("LAYOUT offset 0x%llx size 0x%llx rowPitch 0x%llx\n", (unsigned long long)sl.offset, (unsigned long long)sl.size, (unsigned long long)sl.rowPitch);
      lin_offset = sl.offset; lin_pitch = sl.rowPitch;
    }
    VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
    CK(vkAllocateMemory(d, &ma, 0, &imem[i])); CK(vkBindImageMemory(d, img[i], imem[i], 0));
    VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = img[i], .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = i ? df : cf,
      .subresourceRange = {i ? VK_IMAGE_ASPECT_DEPTH_BIT : VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
    CK(vkCreateImageView(d, &vi, 0, &view[i]));
  }

  // Render pass: clear colour (and depth), store colour, end in TRANSFER_SRC for the copy.
  VkAttachmentDescription at[2] = {
    {0, cf, VK_SAMPLE_COUNT_1_BIT, VK_ATTACHMENT_LOAD_OP_CLEAR, VK_ATTACHMENT_STORE_OP_STORE, VK_ATTACHMENT_LOAD_OP_DONT_CARE,
     VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL},
    {0, df, VK_SAMPLE_COUNT_1_BIT, VK_ATTACHMENT_LOAD_OP_CLEAR, VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_ATTACHMENT_LOAD_OP_DONT_CARE,
     VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL}};
  VkAttachmentReference cref = {0, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL}, dref = {1, VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL};
  VkSubpassDescription sp = {0, VK_PIPELINE_BIND_POINT_GRAPHICS, .colorAttachmentCount = 1, .pColorAttachments = &cref,
    .pDepthStencilAttachment = DEPTH ? &dref : 0};
  VkSubpassDependency dep = {0, VK_SUBPASS_EXTERNAL, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT,
    VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT, 0};
  VkRenderPassCreateInfo rpc = {VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, .attachmentCount = 1 + DEPTH, .pAttachments = at,
    .subpassCount = 1, .pSubpasses = &sp, .dependencyCount = 1, .pDependencies = &dep};
  VkRenderPass rp; CK(vkCreateRenderPass(d, &rpc, 0, &rp));
  VkFramebufferCreateInfo fbc = {VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO, .renderPass = rp, .attachmentCount = 1 + DEPTH, .pAttachments = view,
    .width = W, .height = H, .layers = 1};
  VkFramebuffer fb; CK(vkCreateFramebuffer(d, &fbc, 0, &fb));

  // Pipeline (also built for clear=1, so that only the command buffer differs).
  VkPushConstantRange pcr[2] = {{VK_SHADER_STAGE_VERTEX_BIT, 0, 32}, {VK_SHADER_STAGE_FRAGMENT_BIT, 32, 16}};
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .pushConstantRangeCount = VB ? 1 : 2, .pPushConstantRanges = VB ? &pcr[1] : pcr};
  VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &plc, 0, &pl));
  uint32_t *vs, *fs; size_t vl, fl;
  if (load(VB ? "tri_vb.vert.spv" : "tri.vert.spv", &vs, &vl) || load("tri.frag.spv", &fs, &fl)) return 1;
  VkShaderModuleCreateInfo smc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = vl, .pCode = vs}; VkShaderModule vm, fm;
  CK(vkCreateShaderModule(d, &smc, 0, &vm)); smc.codeSize = fl; smc.pCode = fs; CK(vkCreateShaderModule(d, &smc, 0, &fm));
  VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = vm, .pName = "main"},
    {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .module = fm, .pName = "main"}};
  VkVertexInputBindingDescription vbd = {0, 8, VK_VERTEX_INPUT_RATE_VERTEX};
  VkVertexInputAttributeDescription vad = {0, 0, VK_FORMAT_R32G32_SFLOAT, 0};
  VkPipelineVertexInputStateCreateInfo vis = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO,
    .vertexBindingDescriptionCount = VB ? 1 : 0, .pVertexBindingDescriptions = &vbd, .vertexAttributeDescriptionCount = VB ? 1 : 0, .pVertexAttributeDescriptions = &vad};
  VkPipelineInputAssemblyStateCreateInfo ias = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
  VkViewport vp = {0, 0, (float)W, (float)H, 0, 1}; VkRect2D sc = {{0, 0}, {W, H}};
  VkPipelineViewportStateCreateInfo vps = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .pViewports = &vp, .scissorCount = 1, .pScissors = &sc};
  VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .polygonMode = VK_POLYGON_MODE_FILL,
    .cullMode = VK_CULL_MODE_NONE, .frontFace = VK_FRONT_FACE_COUNTER_CLOCKWISE, .lineWidth = 1};
  VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = VK_SAMPLE_COUNT_1_BIT};
  VkPipelineDepthStencilStateCreateInfo ds = {VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO, .depthTestEnable = VK_TRUE,
    .depthWriteEnable = VK_TRUE, .depthCompareOp = VK_COMPARE_OP_LESS};
  VkPipelineColorBlendAttachmentState cba = {.colorWriteMask = 0xf};
  VkPipelineColorBlendStateCreateInfo cbs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = 1, .pAttachments = &cba};
  VkGraphicsPipelineCreateInfo gpc = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .stageCount = 2, .pStages = st, .pVertexInputState = &vis,
    .pInputAssemblyState = &ias, .pViewportState = &vps, .pRasterizationState = &rs, .pMultisampleState = &ms, .pDepthStencilState = DEPTH ? &ds : 0,
    .pColorBlendState = &cbs, .layout = pl, .renderPass = rp};
  VkPipeline pi; CK(vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &pi));

  // Host-visible buffers: vertex positions (vb=1) and the readback.
  VkBuffer buf[2]; VkDeviceMemory bmem[2]; void *bp[2];
  VkDeviceSize bsz[2] = {(VkDeviceSize)TRIS * 3 * 8, (VkDeviceSize)W * H * 4};
  VkBufferUsageFlags bu[2] = {VK_BUFFER_USAGE_VERTEX_BUFFER_BIT, VK_BUFFER_USAGE_TRANSFER_DST_BIT};
  for (int i = 0; i < 2; i++) {
    VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = bsz[i], .usage = bu[i]}; CK(vkCreateBuffer(d, &bc, 0, &buf[i]));
    VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, buf[i], &mr);
    int mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
    if (mt < 0) { printf("FAIL no host-visible memory\n"); return 1; }
    VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
    CK(vkAllocateMemory(d, &ma, 0, &bmem[i])); CK(vkBindBufferMemory(d, buf[i], bmem[i], 0)); CK(vkMapMemory(d, bmem[i], 0, VK_WHOLE_SIZE, 0, &bp[i]));
  }
  float *vtx = bp[0]; for (uint32_t t = 0; t < TRIS; t++) for (int k = 0; k < 3; k++) vertex(t, k, &vtx[(t * 3 + k) * 2], &vtx[(t * 3 + k) * 2 + 1]);
  uint32_t *px = bp[1]; for (uint32_t i = 0; i < W * H; i++) px[i] = 0xdeadbeef;
  struct { float v[6]; int32_t n; float pad; float c[4]; } pc;
  memcpy(pc.v, BASE[POS], sizeof pc.v); pc.n = (int32_t)TRIS; pc.pad = 0;
  for (int i = 0; i < 4; i++) pc.c[i] = (float)(COLOUR >> (8 * i) & 0xff) / 255.0f;

  VkCommandPoolCreateInfo cpc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cpc, 0, &cp));
  VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 2};
  VkCommandBuffer cb[2]; CK(vkAllocateCommandBuffers(d, &cai, cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};

  // Submit 1: the render pass alone.
  VkClearValue cv[2]; cv[0].color.float32[0] = 0; cv[0].color.float32[1] = 0; cv[0].color.float32[2] = 0x40 / 255.0f; cv[0].color.float32[3] = 1;
  cv[1].depthStencil.depth = 1; cv[1].depthStencil.stencil = 0;
  VkRenderPassBeginInfo rbi = {VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, .renderPass = rp, .framebuffer = fb, .renderArea = sc, .clearValueCount = 1 + DEPTH, .pClearValues = cv};
  vkBeginCommandBuffer(cb[0], &bg); vkCmdBeginRenderPass(cb[0], &rbi, VK_SUBPASS_CONTENTS_INLINE);
  if (!CLEARONLY) {
    vkCmdBindPipeline(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pi);
    if (!VB) vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_VERTEX_BIT, 0, 32, &pc);
    vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_FRAGMENT_BIT, 32, 16, pc.c);
    if (VB) { VkDeviceSize off = 0; vkCmdBindVertexBuffers(cb[0], 0, 1, &buf[0], &off); }
    vkCmdDraw(cb[0], 3 * TRIS, 1, 0, 0);
  }
  vkCmdEndRenderPass(cb[0]); CK(vkEndCommandBuffer(cb[0]));
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe; CK(vkCreateFence(d, &fci, 0, &fe));
  VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb[0]};
  printf("SUBMIT render\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));

  // Submit 2: copy the colour image to the host buffer.
  vkBeginCommandBuffer(cb[1], &bg);
  VkImageMemoryBarrier ib = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, .dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT,
    .oldLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, .newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
    .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = img[0], .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
  vkCmdPipelineBarrier(cb[1], VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, 0, 0, 0, 1, &ib);
  VkBufferImageCopy bic = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {W, H, 1}};
  vkCmdCopyImageToBuffer(cb[1], img[0], VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, buf[1], 1, &bic);
  VkBufferMemoryBarrier bb = {VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT,
    .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .buffer = buf[1], .size = VK_WHOLE_SIZE};
  vkCmdPipelineBarrier(cb[1], VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 0, 0, 1, &bb, 0, 0);
  CK(vkEndCommandBuffer(cb[1])); si.pCommandBuffers = &cb[1];
  printf("SUBMIT copy\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull));

  // host=1: the image memory read directly (linear layout from vkGetImageSubresourceLayout) must equal the copy.
  if (HOST) {
    void *ip; CK(vkMapMemory(d, imem[0], 0, VK_WHOLE_SIZE, 0, &ip)); uint32_t diff = 0;
    for (uint32_t y = 0; y < H; y++) for (uint32_t x = 0; x < W; x++) {
      uint32_t w = *(uint32_t *)((char *)ip + lin_offset + y * lin_pitch + 4 * x);
      if (w != px[y * W + x] && diff++ < 4) printf("DIRECT x=%u y=%u image 0x%08x copy 0x%08x\n", x, y, w, px[y * W + x]);
    }
    printf("DIRECT image memory vs copy: %u of %u pixels differ\n", diff, W * H);
  }

  // Check.
  uint32_t ok = 0, bad = 0, skip = 0, inside = 0;
  for (uint32_t y = 0; y < H; y++) {
    char row[65]; uint32_t rl = 0;
    for (uint32_t x = 0; x < W; x++) {
      uint32_t w = px[y * W + x]; int c = CLEARONLY ? 0 : covered(x + 0.5f, y + 0.5f);
      if (rl < 64) row[rl++] = w == want_colour ? '#' : w == want_clear ? '.' : '?';
      if (c < 0) { skip++; continue; }
      uint32_t want = c ? want_colour : want_clear; inside += c;
      if (w == want) ok++; else if (bad++ < 8) printf("BAD x=%u y=%u got 0x%08x want 0x%08x\n", x, y, w, want);
    }
    row[rl] = 0; if (W <= 64 && H <= 64) printf("ROW %3u %s\n", y, row);
  }
  printf("RESULT %s ok=%u bad=%u edge=%u covered=%u\n", bad ? "FAIL" : "PASS", ok, bad, skip, inside);
  return bad ? 1 : 0;
}
