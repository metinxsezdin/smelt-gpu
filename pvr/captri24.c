// captri24: captri17 plus indexed draws with index-buffer offsets and per-draw scissor (DRAWS-NOTES 9, batch cap24).
// Extra options: ix=16|32 indexed draws (indices 3k..3k+2 for draw k, so ids match the non-indexed run)
//   ixoff=B bind offset in bytes (multiple of 4); ixre=1 rebind the index buffer per draw at ixoff + 3k*size, firstIndex 0
//   (else bound once, firstIndex 3k); sc=1 dynamic scissor set before every draw to the draw's 8x8 cell.
// Based on captri17: Our own small
// Vulkan app (not Apple's code); run under vadump_gfx.so like captri3. 32x32 RGBA8 optimal target, clear 0xff400000.
//
//   captri17 dir=D draws=N pipes=A,B,... seq=0,1,0,... [vb=0|1|2] [vbbind=0|1] [samepush=1] [stride=S] [pal=C0,C1,...]
//   pipes   up to 6 pipeline presets, by letter:
//             k  tri.vert (positions from push constants)  + tri.frag (push colour), opaque
//             s  tri.vert + swz.frag (o = c.bgra)          (other fragment program)
//             z  trz.vert (as tri.vert, z = 0.25)          + tri.frag (other vertex program)
//             b  tri.vert + tri.frag, blend src-alpha over (other blend state; colours are opaque, same picture)
//             v  vb1.vert (vec2 at location 0, binding 0)  + tri.frag
//             w  vb2.vert (vec2 binding 0, float binding 1, x + k with k = 0) + tri.frag
//   seq     pipeline index per draw, repeated cyclically (default 0)
//   draws   1..400. Draw k: triangle in cell k % 16 of a 4x4 grid of 8x8 cells, corners (cx+1,cy+1) (cx+7,cy+1)
//           (cx+1,cy+7) for even k, (cx+7,cy+7) (cx+1,cy+7) (cx+7,cy+1) for odd k; colour pal[k % npal]
//   vb      for v/w pipelines: 0 one buffer, all vertices, firstVertex = 3k (bound once); 1 the same buffer rebound per
//           draw at offset 3k*stride, firstVertex 0; 2 its own buffer per draw (draws <= 64)
//   vbbind  1: rebind the vertex buffer before every draw even when nothing changes (vb=0)
//   stride  binding 0 stride in bytes (default 8, >= 8; the vec2 sits at offset 0)
//   samepush 1: push constants only before draw 0 (every draw then has draw 0's colour and corners); default: per draw
// Every pixel is checked against the layered coverage (edges skipped); prints ROW maps, WORDS and RESULT.
#include <vulkan/vulkan.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define CLEAR_WORD 0xff400000u
#define W 32u
#define H 32u
#define MAXD 400

static const char *DIR = ".";
static char PIPES[8] = "k"; static uint32_t NP = 1, SEQ[64] = {0}, NSEQ = 1, DRAWS = 1, VBM = 0, VBBIND = 0, SAMEPUSH = 0, STRIDE = 8, IX = 0, IXOFF = 0, IXRE = 0, SCSW = 0;
static uint32_t PAL[16] = {0xffff0000u, 0xff00ff00u, 0xff0000ffu, 0xff00ffffu, 0xffff00ffu, 0xffffff00u, 0xffffffffu, 0xff808080u}, NPAL = 8;

static void corners(uint32_t k, float px[3][2]) {
  uint32_t c = k % 16, cx = (c % 4) * 8, cy = (c / 4) * 8;
  float a[3][2] = {{cx + 1.f, cy + 1.f}, {cx + 7.f, cy + 1.f}, {cx + 1.f, cy + 7.f}}, b[3][2] = {{cx + 7.f, cy + 7.f}, {cx + 1.f, cy + 7.f}, {cx + 7.f, cy + 1.f}};
  memcpy(px, k & 1 ? b : a, sizeof a);
}
static int cov(uint32_t k, float x, float y) { // 1 in, 0 out, -1 edge (0.5 px)
  float p[3][2]; corners(k, p); float area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
  float s = area > 0 ? 1.f : -1.f, dmin = 1e9f;
  for (int i = 0; i < 3; i++) { int j = (i + 1) % 3; float ex = p[j][0] - p[i][0], ey = p[j][1] - p[i][1], l = sqrtf(ex * ex + ey * ey);
    float d = s * (ex * (y - p[i][1]) - ey * (x - p[i][0])) / l; if (d < dmin) dmin = d; }
  return dmin >= 0.5f ? 1 : dmin > -0.5f ? -1 : 0;
}
static int load(const char *name, uint32_t **code, size_t *len) {
  char p[512]; snprintf(p, sizeof p, "%s/%s", DIR, name); FILE *f = fopen(p, "rb"); if (!f) { printf("FAIL cannot open %s\n", p); return 1; }
  *code = malloc(65536); *len = fread(*code, 1, 65536, f); fclose(f); return *len == 0;
}
static int memtype(VkPhysicalDevice pd, uint32_t bits, VkMemoryPropertyFlags want) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return (int)i;
  return -1;
}
static int mkbuf(VkPhysicalDevice pd, VkDevice d, VkDeviceSize size, VkBufferUsageFlags use, VkBuffer *b, VkDeviceMemory *m, void **p) {
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = use}; CK(vkCreateBuffer(d, &bc, 0, b));
  VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, *b, &mr);
  int mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT); if (mt < 0) return 1;
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
  CK(vkAllocateMemory(d, &ma, 0, m)); CK(vkBindBufferMemory(d, *b, *m, 0)); CK(vkMapMemory(d, *m, 0, VK_WHOLE_SIZE, 0, p)); return 0;
}
static uint32_t list(const char *e, uint32_t *o, uint32_t max) { uint32_t n = 0; while (*e && n < max) { o[n++] = strtoul(e, (char **)&e, 0); if (*e == ',') e++; else break; } return n; }

int main(int argc, char **argv) {
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='); if (!e) { printf("usage: see captri17.c\n"); return 2; } *e++ = 0; const char *o = argv[i]; uint32_t v = strtoul(e, 0, 0);
    if (!strcmp(o, "dir")) DIR = e; else if (!strcmp(o, "draws")) DRAWS = v; else if (!strcmp(o, "vb")) VBM = v; else if (!strcmp(o, "vbbind")) VBBIND = v;
    else if (!strcmp(o, "samepush")) SAMEPUSH = v; else if (!strcmp(o, "stride")) STRIDE = v;
    else if (!strcmp(o, "ix")) IX = v; else if (!strcmp(o, "ixoff")) IXOFF = v; else if (!strcmp(o, "ixre")) IXRE = v; else if (!strcmp(o, "sc")) SCSW = v;
    else if (!strcmp(o, "pipes")) { NP = 0; for (const char *t = e; *t && NP < 6; t++) if (*t != ',') { if (!strchr("kszbvw", *t)) { printf("bad pipe %c\n", *t); return 2; } PIPES[NP++] = *t; } PIPES[NP] = 0; }
    else if (!strcmp(o, "seq")) NSEQ = list(e, SEQ, 64); else if (!strcmp(o, "pal")) NPAL = list(e, PAL, 16);
    else { printf("unknown option %s\n", o); return 2; }
  }
  for (uint32_t i = 0; i < NSEQ; i++) if (SEQ[i] >= NP) { printf("seq index %u >= pipes\n", SEQ[i]); return 2; }
  if (!DRAWS || DRAWS > MAXD || VBM > 2 || (VBM == 2 && DRAWS > 64) || STRIDE < 8 || STRIDE > 64 || STRIDE % 4 || !NPAL || !NSEQ || (IX && IX != 16 && IX != 32) || IXOFF % 4 || IXOFF > 4096) { printf("bad option value\n"); return 2; }
  printf("CONFIG24 ix=%u ixoff=%u ixre=%u sc=%u ", IX, IXOFF, IXRE, SCSW); printf("CONFIG17 draws=%u pipes=%s seq=", DRAWS, PIPES); for (uint32_t i = 0; i < NSEQ; i++) printf("%s%u", i ? "," : "", SEQ[i]);
  printf(" vb=%u vbbind=%u samepush=%u stride=%u pal=", VBM, VBBIND, SAMEPUSH, STRIDE); for (uint32_t i = 0; i < NPAL; i++) printf("%s0x%08x", i ? "," : "", PAL[i]); printf("\n");

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_1};
  VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd);
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc};
  VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = VK_FORMAT_R8G8B8A8_UNORM, .extent = {W, H, 1},
    .mipLevels = 1, .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_OPTIMAL,
    .usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT, .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED};
  VkImage img; CK(vkCreateImage(d, &ii, 0, &img)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, img, &mr);
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)};
  VkDeviceMemory imem; CK(vkAllocateMemory(d, &ma, 0, &imem)); CK(vkBindImageMemory(d, img, imem, 0));
  VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = img, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = ii.format,
    .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}}; VkImageView view; CK(vkCreateImageView(d, &vi, 0, &view));
  VkAttachmentDescription at = {0, ii.format, VK_SAMPLE_COUNT_1_BIT, VK_ATTACHMENT_LOAD_OP_CLEAR, VK_ATTACHMENT_STORE_OP_STORE, VK_ATTACHMENT_LOAD_OP_DONT_CARE,
    VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL};
  VkAttachmentReference cref = {0, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL};
  VkSubpassDescription sp = {0, VK_PIPELINE_BIND_POINT_GRAPHICS, .colorAttachmentCount = 1, .pColorAttachments = &cref};
  VkRenderPassCreateInfo rpc = {VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, .attachmentCount = 1, .pAttachments = &at, .subpassCount = 1, .pSubpasses = &sp};
  VkRenderPass rp; CK(vkCreateRenderPass(d, &rpc, 0, &rp));
  VkFramebufferCreateInfo fbc = {VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO, .renderPass = rp, .attachmentCount = 1, .pAttachments = &view, .width = W, .height = H, .layers = 1};
  VkFramebuffer fb; CK(vkCreateFramebuffer(d, &fbc, 0, &fb));

  // One pipeline layout for all presets: vertex push 0..32 (v[3], n), fragment colour 32..48.
  VkPushConstantRange pcr[2] = {{VK_SHADER_STAGE_VERTEX_BIT, 0, 32}, {VK_SHADER_STAGE_FRAGMENT_BIT, 32, 16}};
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .pushConstantRangeCount = 2, .pPushConstantRanges = pcr};
  VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &plc, 0, &pl));
  VkPipeline pi[6];
  for (uint32_t k = 0; k < NP; k++) {
    char c = PIPES[k]; const char *vn = c == 'z' ? "trz.vert.spv" : c == 'v' ? "vb1.vert.spv" : c == 'w' ? "vb2.vert.spv" : "tri.vert.spv", *fn = c == 's' ? "swz.frag.spv" : "tri.frag.spv";
    uint32_t *vs, *fs; size_t vl, fl; if (load(vn, &vs, &vl) || load(fn, &fs, &fl)) return 1;
    VkShaderModuleCreateInfo smc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = vl, .pCode = vs}; VkShaderModule vm, fm;
    CK(vkCreateShaderModule(d, &smc, 0, &vm)); smc.codeSize = fl; smc.pCode = fs; CK(vkCreateShaderModule(d, &smc, 0, &fm));
    VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = vm, .pName = "main"},
      {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .module = fm, .pName = "main"}};
    VkVertexInputBindingDescription vbd[2] = {{0, STRIDE, VK_VERTEX_INPUT_RATE_VERTEX}, {1, 4, VK_VERTEX_INPUT_RATE_VERTEX}};
    VkVertexInputAttributeDescription vad[2] = {{0, 0, VK_FORMAT_R32G32_SFLOAT, 0}, {1, 1, VK_FORMAT_R32_SFLOAT, 0}};
    uint32_t nb = c == 'v' ? 1 : c == 'w' ? 2 : 0;
    VkPipelineVertexInputStateCreateInfo vis = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO, .vertexBindingDescriptionCount = nb, .pVertexBindingDescriptions = vbd,
      .vertexAttributeDescriptionCount = nb, .pVertexAttributeDescriptions = vad};
    VkPipelineInputAssemblyStateCreateInfo ias = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
    VkViewport vp = {0, 0, W, H, 0, 1}; VkRect2D sc = {{0, 0}, {W, H}};
    VkPipelineViewportStateCreateInfo vps = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .pViewports = &vp, .scissorCount = 1, .pScissors = &sc};
    VkDynamicState dyn = VK_DYNAMIC_STATE_SCISSOR; VkPipelineDynamicStateCreateInfo dsc = {VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, .dynamicStateCount = SCSW ? 1 : 0, .pDynamicStates = &dyn};
    VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .polygonMode = VK_POLYGON_MODE_FILL, .cullMode = VK_CULL_MODE_NONE, .lineWidth = 1};
    VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = VK_SAMPLE_COUNT_1_BIT};
    VkPipelineColorBlendAttachmentState cba = {.colorWriteMask = 0xf};
    if (c == 'b') cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_SRC_ALPHA, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, 0xf};
    VkPipelineColorBlendStateCreateInfo cbs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = 1, .pAttachments = &cba};
    VkGraphicsPipelineCreateInfo gpc = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .stageCount = 2, .pStages = st, .pVertexInputState = &vis,
      .pInputAssemblyState = &ias, .pViewportState = &vps, .pRasterizationState = &rs, .pMultisampleState = &ms, .pColorBlendState = &cbs, .pDynamicState = &dsc, .layout = pl, .renderPass = rp};
    CK(vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &pi[k]));
  }

  // Vertex data: per draw 3 vertices (pixel corners -> NDC); binding 1 zeros.
  uint32_t nbuf = VBM == 2 ? DRAWS : 1; static VkBuffer vb[64], kb; static VkDeviceMemory vm_[64], km; void *vp_[64], *kp;
  for (uint32_t b = 0; b < nbuf; b++) {
    uint32_t nd = VBM == 2 ? 1 : DRAWS; if (mkbuf(pd, d, (VkDeviceSize)nd * 3 * STRIDE, VK_BUFFER_USAGE_VERTEX_BUFFER_BIT, &vb[b], &vm_[b], &vp_[b])) return 1;
    memset(vp_[b], 0, (size_t)nd * 3 * STRIDE);
    for (uint32_t j = 0; j < nd; j++) { float p[3][2]; corners(VBM == 2 ? b : j, p);
      for (int t = 0; t < 3; t++) { float f[2] = {p[t][0] / 16.f - 1.f, p[t][1] / 16.f - 1.f}; memcpy((char *)vp_[b] + (j * 3 + t) * STRIDE, f, 8); } }
  }
  if (mkbuf(pd, d, (VkDeviceSize)DRAWS * 3 * 4, VK_BUFFER_USAGE_VERTEX_BUFFER_BIT, &kb, &km, &kp)) return 1; memset(kp, 0, (size_t)DRAWS * 12);
  VkBuffer ib = 0; VkDeviceMemory imm; void *ip = 0;
  if (IX) { if (mkbuf(pd, d, IXOFF + (VkDeviceSize)DRAWS * 3 * 4 + 64, VK_BUFFER_USAGE_INDEX_BUFFER_BIT, &ib, &imm, &ip)) return 1;
    memset(ip, 0xff, IXOFF + (size_t)DRAWS * 12 + 64);
    for (uint32_t i = 0; i < DRAWS * 3; i++) { if (IX == 16) ((uint16_t *)((char *)ip + IXOFF))[i] = (uint16_t)i; else ((uint32_t *)((char *)ip + IXOFF))[i] = i; } }
  VkBuffer rb; VkDeviceMemory rm; void *rp_; if (mkbuf(pd, d, W * H * 4, VK_BUFFER_USAGE_TRANSFER_DST_BIT, &rb, &rm, &rp_)) return 1;
  uint32_t *px = rp_; for (uint32_t i = 0; i < W * H; i++) px[i] = 0xdeadbeef;

  VkCommandPoolCreateInfo cpc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cpc, 0, &cp));
  VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 2};
  VkCommandBuffer cb[2]; CK(vkAllocateCommandBuffers(d, &cai, cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};
  VkClearValue cv; cv.color.float32[0] = 0; cv.color.float32[1] = 0; cv.color.float32[2] = 0x40 / 255.0f; cv.color.float32[3] = 1;
  VkRenderPassBeginInfo rbi = {VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, .renderPass = rp, .framebuffer = fb, .renderArea = {{0, 0}, {W, H}}, .clearValueCount = 1, .pClearValues = &cv};
  vkBeginCommandBuffer(cb[0], &bg); vkCmdBeginRenderPass(cb[0], &rbi, VK_SUBPASS_CONTENTS_INLINE);
  int bound = -1, vbbound = -1;
  for (uint32_t k = 0; k < DRAWS; k++) {
    uint32_t p = SEQ[k % NSEQ]; char c = PIPES[p];
    if ((int)p != bound) { vkCmdBindPipeline(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pi[p]); bound = (int)p; }
    if (!SAMEPUSH || k == 0) {
      struct { float v[6]; int32_t n; float pad; float c[4]; } pc; float q[3][2]; corners(k, q);
      for (int t = 0; t < 3; t++) { pc.v[2 * t] = q[t][0] / 16.f - 1.f; pc.v[2 * t + 1] = q[t][1] / 16.f - 1.f; } pc.n = 1; pc.pad = 0;
      for (int i = 0; i < 4; i++) pc.c[i] = (float)(PAL[k % NPAL] >> (8 * i) & 0xff) / 255.0f;
      vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_VERTEX_BIT, 0, 32, &pc); vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_FRAGMENT_BIT, 32, 16, pc.c);
    }
    uint32_t first = 0;
    if (c == 'v' || c == 'w') {
      VkBuffer bs[2] = {vb[VBM == 2 ? k : 0], kb}; VkDeviceSize off[2] = {VBM == 1 ? (VkDeviceSize)k * 3 * STRIDE : 0, 0};
      int want = VBM == 0 ? 0 : (int)k;
      if (vbbound != want || VBBIND) { vkCmdBindVertexBuffers(cb[0], 0, c == 'w' ? 2 : 1, bs, off); vbbound = want; }
      first = VBM == 0 ? 3 * k : 0;
      if (c == 'w' && VBM != 0) { VkDeviceSize o1 = (VkDeviceSize)k * 12; vkCmdBindVertexBuffers(cb[0], 1, 1, &kb, &o1); }
    }
    if (SCSW) { uint32_t c = k % 16; VkRect2D r = {{(int32_t)(c % 4) * 8, (int32_t)(c / 4) * 8}, {8, 8}}; vkCmdSetScissor(cb[0], 0, 1, &r); }
    if (IX) {
      VkIndexType it = IX == 16 ? VK_INDEX_TYPE_UINT16 : VK_INDEX_TYPE_UINT32; uint32_t sz = IX / 8;
      if (IXRE) vkCmdBindIndexBuffer(cb[0], ib, IXOFF + (VkDeviceSize)k * 3 * sz, it); else if (k == 0) vkCmdBindIndexBuffer(cb[0], ib, IXOFF, it);
      /* index values are 3k.. so gl_VertexIndex matches the non-indexed draw; vertexOffset cancels firstVertex for v/w */
      vkCmdDrawIndexed(cb[0], 3, 1, IXRE ? 0 : 3 * k, (int32_t)first - (int32_t)(3 * k), 0);
    } else vkCmdDraw(cb[0], 3, 1, first, 0);
  }
  vkCmdEndRenderPass(cb[0]); CK(vkEndCommandBuffer(cb[0]));
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe; CK(vkCreateFence(d, &fci, 0, &fe));
  VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb[0]};
  printf("SUBMIT render\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));
  vkBeginCommandBuffer(cb[1], &bg);
  VkBufferImageCopy bic = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {W, H, 1}};
  vkCmdCopyImageToBuffer(cb[1], img, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, rb, 1, &bic);
  VkBufferMemoryBarrier bb = {VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT,
    .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .buffer = rb, .size = VK_WHOLE_SIZE};
  vkCmdPipelineBarrier(cb[1], VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 0, 0, 1, &bb, 0, 0);
  CK(vkEndCommandBuffer(cb[1])); si.pCommandBuffers = &cb[1];
  printf("SUBMIT copy\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull));

  uint32_t ok = 0, bad = 0, skip = 0;
  for (uint32_t y = 0; y < H; y++) {
    char row[W + 1]; row[W] = 0;
    for (uint32_t x = 0; x < W; x++) {
      uint32_t w = px[y * W + x], e = CLEAR_WORD; int edge = 0;
      for (uint32_t k = 0; k < DRAWS; k++) { int c = cov(k, x + .5f, y + .5f); if (c < 0) edge = 1; if (c == 1) {
        uint32_t col = PAL[(SAMEPUSH ? 0 : k) % NPAL]; if (SAMEPUSH) { /* positions of draw 0 for push-only pipelines */ }
        e = PIPES[SEQ[k % NSEQ]] == 's' ? (col & 0xff00ff00u) | (col >> 16 & 0xff) | (col & 0xff) << 16 : col; } }
      row[x] = w == CLEAR_WORD ? '.' : w == e ? '#' : '?';
      if (edge) { skip++; continue; }
      if (w == e) ok++; else if (bad++ < 8) printf("BAD x=%u y=%u got 0x%08x want 0x%08x\n", x, y, w, e);
    }
    printf("ROW %3u %s\n", y, row);
  }
  printf("RESULT %s ok=%u bad=%u edge=%u\n", bad ? "FAIL" : "PASS", ok, bad, skip);
  return bad ? 1 : 0;
}
