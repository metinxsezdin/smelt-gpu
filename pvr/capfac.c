// capfac: iOS's UI fragment shaders that multiply by a half factor, as metal2vulkan's modules through the VENDOR's Vulkan driver, over every value of an
// 8-bit texel; and our own GLSL of the same formula beside them, in the same harness. vadump_gfx.so keeps the vendor's programs, this program the picture.
// Our own small Vulkan app, after captrim2v.c. iOS's modules lie in the capture's push/ folder alone, never in git. Built as captri.
//   captri dir=D name=N va=LOC:OFF:F,... vpe=E fpb=B fpe=F push=OFF:KIND:N,... [mem=SLOT:BYTE:HEX,...] [att=1..3] [blend=0|1] [clr=RRGGBBAA]
//   D/tri.vert.spv, D/tri.frag.spv. Writes o/N.bgra: 256 x 32 words, B8G8R8A8.
//   va: the vertex attributes (F: 4f, 2f, 4h) out of our 48-byte vertex: +0 position float4, +16 coordinate float2, +32 colour half4
//   push: fields of the push block. v / f: address of the vertex / fragment stage's buffer slot N, less 2^31 (as iDroid's runtime gives it); t: image N and the
//     word of Metal's format 80; s: sampler N, its word 0; c: sampler N of the shader's own. vpe, fpb, fpe: the two ranges
//   mem: bytes in a fragment buffer slot
//   set0=1: another layout, that of the learn rounds' shaders (tools/learn/gen10f.py), and no push block: set 0 binding 0 the texture and binding 1 the noise, each with
//     its sampler, binding 3 the uniform buffer in fragment slot 1, binding 4 that in slot 2. Shaders may use 16-bit arithmetic
//   live=1: the device features iDroid's runtime enables where they are there (metal2vulkan-runtime floor.rs; nullDescriptor among them), and dynamic rendering in place of a
//     render pass, which puts colour 0 at the tile word iOS's passes have. Prints what is there
// The picture: row y is a quad of its own over the texture's row y, so pixel x shows texel x, all 256 values. Texture: row 0 (x,x,x,x), 1 (x,x,x,255),
//   2 (x,255-x,x^5a,255), 3 (3x,5x,7x,x), else a fixed pseudo-random row; rows 16-31 as 0-15. Colour: rows 0-15 one of 8 colours whose halves are exact or
//   rounded, rows 16-31 from one of them to another. Image 2 is 32x32 noise. RESULT PASS: the draw went through; what it shows is judged offline.
#include <vulkan/vulkan.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define W 256u
#define H 32u
#define BIAS 0x80000000ull
#define SLOT 1024u         // bytes of a buffer slot: vertex slots from 0, fragment slots from 8 on
static const char *DIR = ".", *NAME = 0, *VA = "", *PUSH = "", *MEM = "";
static uint32_t ATT = 3, BLEND = 0, CLR = 0, VPE = 0, FPB = 0, FPE = 0, SET0 = 0, LIVE = 0;
static int load(const char *name, uint32_t **code, size_t *len) {
  char p[512]; snprintf(p, sizeof p, "%s/%s", DIR, name); FILE *f = fopen(p, "rb"); if (!f) { printf("FAIL cannot open %s\n", p); return 1; }
  *code = malloc(1 << 20); *len = fread(*code, 1, 1 << 20, f); fclose(f); return *len == 0;
}
static int memtype(VkPhysicalDevice pd, uint32_t bits, VkMemoryPropertyFlags want) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return (int)i;
  return -1;
}
static int mkbuf(VkPhysicalDevice pd, VkDevice d, VkDeviceSize size, VkBufferUsageFlags use, VkBuffer *b, void **p) {
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = use}; CK(vkCreateBuffer(d, &bc, 0, b));
  VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, *b, &mr);
  int mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT); if (mt < 0) { printf("FAIL no host memory\n"); return 1; }
  VkMemoryAllocateFlagsInfo fl = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_FLAGS_INFO, .flags = VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT};
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = (use & VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT) ? &fl : 0, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
  VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, *b, m, 0)); CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, p)); memset(*p, 0, size); return 0;
}
static int mkimg(VkPhysicalDevice pd, VkDevice d, VkFormat f, uint32_t w, uint32_t h, VkImageUsageFlags use, VkImage *img, VkImageView *view) {
  VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = f, .extent = {w, h, 1}, .mipLevels = 1, .arrayLayers = 1,
    .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = use, .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED};
  CK(vkCreateImage(d, &ii, 0, img)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, *img, &mr);
  int mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT); if (mt < 0) { printf("FAIL no image memory\n"); return 1; }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
  VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindImageMemory(d, *img, m, 0));
  VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = *img, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = f, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
  CK(vkCreateImageView(d, &vi, 0, view)); return 0;
}
static void barrier(VkCommandBuffer cb, VkImage img, VkImageLayout from, VkImageLayout to, VkAccessFlags sa, VkAccessFlags da, VkPipelineStageFlags ss, VkPipelineStageFlags ds) {
  VkImageMemoryBarrier b = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = sa, .dstAccessMask = da, .oldLayout = from, .newLayout = to,
    .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = img, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
  vkCmdPipelineBarrier(cb, ss, ds, 0, 0, 0, 0, 0, 1, &b);
}
static uint32_t rnd(uint32_t a) { a ^= a >> 16; a *= 0x45d9f3bu; a ^= a >> 16; a *= 0x45d9f3bu; return a ^ a >> 16; }
static uint32_t texel(uint32_t x, uint32_t y) { // R | G << 8 | B << 16 | A << 24; pvr/tools/genfac.py has the same
  y %= 16; if (y == 0) return x * 0x01010101u; if (y == 1) return x * 0x010101u | 0xff000000u;
  if (y == 2) return x | (255 - x) << 8 | (x ^ 0x5a) << 16 | 0xff000000u;
  if (y == 3) return (3 * x & 255) | (5 * x & 255) << 8 | (7 * x & 255) << 16 | x << 24;
  return rnd(x | y << 8 | 0x10000);
}
static const uint16_t COL[8][4] = { // halves: 1; 0.5; {0.25, 0.5, 0.75, 1}; {200, 100, 50, 255} / 255; {0.1, 0.3, 0.7, 0.9}; {1, 0, 1, 0.5}; {33, 66, 99, 132} / 255; 0.9214
  {0x3c00, 0x3c00, 0x3c00, 0x3c00}, {0x3800, 0x3800, 0x3800, 0x3800}, {0x3400, 0x3800, 0x3a00, 0x3c00}, {0x3a46, 0x3646, 0x3246, 0x3c00},
  {0x2e66, 0x34cd, 0x399a, 0x3b33}, {0x3c00, 0, 0x3c00, 0x3800}, {0x3024, 0x3424, 0x3636, 0x3824}, {0x3b5f, 0x3b5f, 0x3b5f, 0x3b5f}};
static char *next(char **s, char sep) { char *a = *s; if (!a || !*a) return 0; char *e = strchr(a, sep); if (e) { *e = 0; *s = e + 1; } else *s = 0; return a; }

int main(int argc, char **argv) {
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='); if (!e) { printf("usage: see capfac.c\n"); return 2; } *e++ = 0; const char *o = argv[i]; uint32_t v = strtoul(e, 0, 0);
    if (!strcmp(o, "dir")) DIR = e; else if (!strcmp(o, "name")) NAME = e; else if (!strcmp(o, "va")) VA = e; else if (!strcmp(o, "push")) PUSH = e; else if (!strcmp(o, "mem")) MEM = e;
    else if (!strcmp(o, "att")) ATT = v; else if (!strcmp(o, "blend")) BLEND = v; else if (!strcmp(o, "clr")) CLR = strtoul(e, 0, 16);
    else if (!strcmp(o, "vpe")) VPE = v; else if (!strcmp(o, "fpb")) FPB = v; else if (!strcmp(o, "fpe")) FPE = v; else if (!strcmp(o, "set0")) SET0 = v; else if (!strcmp(o, "live")) LIVE = v; else { printf("unknown option %s\n", o); return 2; }
  }
  if (!NAME || !*NAME || strchr(NAME, '/') || !ATT || ATT > 3 || BLEND > 1 || SET0 > 1 || LIVE > 1 || (SET0 ? (VPE | FPB | FPE) != 0 || *PUSH : !VPE) || VPE > 256 || FPB > FPE || FPE > 256 || (VPE | FPB | FPE) & 3) { printf("bad option value\n"); return 2; }
  printf("CONFIGFAC name=%s va=%s push=%s mem=%s att=%u blend=%u clr=%08x vertex 0..%u fragment %u..%u\n", NAME, VA, PUSH, MEM, ATT, BLEND, CLR, VPE, FPB, FPE);

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = LIVE ? VK_API_VERSION_1_3 : VK_API_VERSION_1_2};
  VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd); if (!n) { printf("FAIL no device\n"); return 1; }
  VkPhysicalDeviceVulkan12Features h12 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES};
  VkPhysicalDeviceFeatures2 hf = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &h12}; vkGetPhysicalDeviceFeatures2(pd, &hf);
  VkPhysicalDeviceVulkan12Features e12 = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .bufferDeviceAddress = VK_TRUE, .runtimeDescriptorArray = VK_TRUE,
    .descriptorBindingPartiallyBound = VK_TRUE, .descriptorBindingUpdateUnusedWhilePending = VK_TRUE, .descriptorBindingSampledImageUpdateAfterBind = VK_TRUE,
    .descriptorBindingStorageImageUpdateAfterBind = VK_TRUE, .descriptorBindingUniformTexelBufferUpdateAfterBind = VK_TRUE, .descriptorBindingStorageTexelBufferUpdateAfterBind = VK_TRUE,
    .descriptorIndexing = h12.descriptorIndexing, .shaderFloat16 = SET0 ? h12.shaderFloat16 : VK_FALSE};
  if (SET0 && !h12.shaderFloat16) { printf("FAIL no shaderFloat16\n"); return 1; }
  VkPhysicalDeviceFeatures2 ef = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &e12}; ef.features.shaderInt64 = VK_TRUE;
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &ef, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc};
  // live: what the runtime asks of a device, each if it is there
  VkPhysicalDeviceRobustness2FeaturesEXT hr = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_EXT}, er = hr; VkPhysicalDeviceVulkan13Features h13 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES}, e13 = h13;
  VkPhysicalDeviceVulkan11Features h11 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_1_FEATURES, .pNext = &h13}, e11 = h11; const char *ext = VK_EXT_ROBUSTNESS_2_EXTENSION_NAME; int rob = 0;
  if (LIVE) {
    static VkExtensionProperties xp[512]; uint32_t nx = 512; vkEnumerateDeviceExtensionProperties(pd, 0, &nx, xp); for (uint32_t i = 0; i < nx; i++) rob |= !strcmp(xp[i].extensionName, ext);
    h12.pNext = &h11; h13.pNext = rob ? &hr : 0; vkGetPhysicalDeviceFeatures2(pd, &hf); e12 = (VkPhysicalDeviceVulkan12Features){.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .pNext = &e11};
#define TAKE(e, h, f) (e).f = (h).f
    TAKE(ef.features, hf.features, shaderInt64); TAKE(ef.features, hf.features, shaderInt16); TAKE(ef.features, hf.features, shaderSampledImageArrayDynamicIndexing); TAKE(ef.features,
    hf.features, shaderStorageImageArrayDynamicIndexing); TAKE(ef.features, hf.features, shaderStorageImageWriteWithoutFormat); TAKE(ef.features, hf.features, shaderStorageImageExtendedFormats);
    TAKE(ef.features, hf.features, samplerAnisotropy); TAKE(ef.features, hf.features, shaderImageGatherExtended); TAKE(ef.features, hf.features, independentBlend); TAKE(ef.features, hf.features,
    fragmentStoresAndAtomics); TAKE(ef.features, hf.features, fullDrawIndexUint32); TAKE(ef.features, hf.features, imageCubeArray); TAKE(ef.features, hf.features, depthClamp); TAKE(ef.features,
    hf.features, sampleRateShading); TAKE(e11, h11, storageBuffer16BitAccess); TAKE(e11, h11, multiview); TAKE(e11, h11, shaderDrawParameters); TAKE(e12, h12, bufferDeviceAddress); TAKE(e12,
    h12, descriptorIndexing); TAKE(e12, h12, runtimeDescriptorArray); TAKE(e12, h12, descriptorBindingPartiallyBound); TAKE(e12, h12, descriptorBindingUpdateUnusedWhilePending); TAKE(e12, h12,
    descriptorBindingSampledImageUpdateAfterBind); TAKE(e12, h12, descriptorBindingStorageImageUpdateAfterBind); TAKE(e12, h12, descriptorBindingUniformTexelBufferUpdateAfterBind); TAKE(e12,
    h12, descriptorBindingStorageTexelBufferUpdateAfterBind); TAKE(e12, h12, shaderSampledImageArrayNonUniformIndexing); TAKE(e12, h12, shaderStorageImageArrayNonUniformIndexing); TAKE(e12, h12,
    shaderUniformTexelBufferArrayDynamicIndexing); TAKE(e12, h12, shaderStorageTexelBufferArrayDynamicIndexing); TAKE(e12, h12, shaderUniformTexelBufferArrayNonUniformIndexing); TAKE(e12, h12,
    shaderStorageTexelBufferArrayNonUniformIndexing); TAKE(e12, h12, shaderFloat16); TAKE(e12, h12, shaderInt8); TAKE(e12, h12, scalarBlockLayout); TAKE(e12, h12, uniformBufferStandardLayout);
    TAKE(e12, h12, vulkanMemoryModel); TAKE(e12, h12, vulkanMemoryModelDeviceScope); TAKE(e12, h12, shaderSubgroupExtendedTypes); TAKE(e12, h12, timelineSemaphore); TAKE(e12, h12,
    hostQueryReset); TAKE(e13, h13, subgroupSizeControl); TAKE(e13, h13, computeFullSubgroups); TAKE(e13, h13, robustImageAccess); TAKE(e13, h13, shaderDemoteToHelperInvocation); TAKE(e13, h13,
    shaderTerminateInvocation); TAKE(e13, h13, shaderZeroInitializeWorkgroupMemory); TAKE(e13, h13, synchronization2); TAKE(e13, h13, dynamicRendering); TAKE(e13, h13,
    pipelineCreationCacheControl); TAKE(e13, h13, maintenance4); TAKE(er, hr, nullDescriptor); TAKE(er, hr, robustImageAccess2);
    e11.pNext = &e13; e13.pNext = rob ? &er : 0; dc.enabledExtensionCount = rob ? 1 : 0; dc.ppEnabledExtensionNames = &ext;
    printf("LIVE features: float16 %u nullDescriptor %u robustImageAccess %u robustImageAccess2 %u dynamicRendering %u storageBuffer16 %u int8 %u\n", e12.shaderFloat16, er.nullDescriptor, e13.robustImageAccess, er.robustImageAccess2, e13.dynamicRendering,
      e11.storageBuffer16BitAccess, e12.shaderInt8);
    if (!e13.dynamicRendering || !e12.shaderFloat16 || !er.nullDescriptor) { printf("FAIL the live features are not all there\n"); return 1; }
  }
  VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  VkFormat fmt[3] = {VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R16G16B16A16_SFLOAT, VK_FORMAT_R32_SFLOAT}; VkImage img[3]; VkImageView view[3];
  VkAttachmentDescription at[3]; VkAttachmentReference cref[3];
  for (uint32_t k = 0; k < ATT; k++) {
    if (mkimg(pd, d, fmt[k], W, H, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | (k ? 0 : VK_IMAGE_USAGE_TRANSFER_SRC_BIT), &img[k], &view[k])) return 1;
    at[k] = (VkAttachmentDescription){0, fmt[k], VK_SAMPLE_COUNT_1_BIT, VK_ATTACHMENT_LOAD_OP_CLEAR, k ? VK_ATTACHMENT_STORE_OP_DONT_CARE : VK_ATTACHMENT_STORE_OP_STORE, VK_ATTACHMENT_LOAD_OP_DONT_CARE,
      VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_IMAGE_LAYOUT_UNDEFINED, k ? VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL : VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL};
    cref[k] = (VkAttachmentReference){k, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL};
  }
  VkSubpassDescription sp = {0, VK_PIPELINE_BIND_POINT_GRAPHICS, .colorAttachmentCount = ATT, .pColorAttachments = cref};
  VkRenderPassCreateInfo rpc = {VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, .attachmentCount = ATT, .pAttachments = at, .subpassCount = 1, .pSubpasses = &sp}; VkRenderPass rp; CK(vkCreateRenderPass(d, &rpc, 0, &rp));
  VkFramebufferCreateInfo fbc = {VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO, .renderPass = rp, .attachmentCount = ATT, .pAttachments = view, .width = W, .height = H, .layers = 1}; VkFramebuffer fb; CK(vkCreateFramebuffer(d, &fbc, 0, &fb));

  // metal2vulkan's pipeline layout: set 0 empty, set 1 the runtime's arrays
  VkDescriptorType ty[8] = {VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, VK_DESCRIPTOR_TYPE_SAMPLER, VK_DESCRIPTOR_TYPE_SAMPLER, VK_DESCRIPTOR_TYPE_SAMPLER,
    VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER};
  uint32_t cnt[8] = {65536, 65536, 4000, 4000, 4000, 65536, 65536, 1}; VkDescriptorSetLayoutBinding lb[8]; VkDescriptorBindingFlags bf[8];
  for (uint32_t b = 0; b < 8; b++) {
    lb[b] = (VkDescriptorSetLayoutBinding){b, ty[b], cnt[b], VK_SHADER_STAGE_ALL, 0};
    bf[b] = b == 7 ? 0 : VK_DESCRIPTOR_BINDING_UPDATE_AFTER_BIND_BIT | VK_DESCRIPTOR_BINDING_UPDATE_UNUSED_WHILE_PENDING_BIT | VK_DESCRIPTOR_BINDING_PARTIALLY_BOUND_BIT;
  }
  VkDescriptorSetLayoutBindingFlagsCreateInfo lbf = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_BINDING_FLAGS_CREATE_INFO, .bindingCount = 8, .pBindingFlags = bf};
  VkDescriptorSetLayoutCreateInfo lc1 = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .pNext = &lbf, .flags = VK_DESCRIPTOR_SET_LAYOUT_CREATE_UPDATE_AFTER_BIND_POOL_BIT, .bindingCount = 8, .pBindings = lb};
  VkDescriptorSetLayoutCreateInfo lc0 = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO};
  VkDescriptorSetLayout sl[2]; CK(vkCreateDescriptorSetLayout(d, &lc0, 0, &sl[0])); CK(vkCreateDescriptorSetLayout(d, &lc1, 0, &sl[1]));
  VkPushConstantRange pcr[2] = {{VK_SHADER_STAGE_VERTEX_BIT, 0, VPE}, {VK_SHADER_STAGE_FRAGMENT_BIT, FPB, FPE - FPB}};
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 2, .pSetLayouts = sl, .pushConstantRangeCount = FPE > FPB ? 2 : 1, .pPushConstantRanges = pcr};
  // set0: the learn rounds' layout
  VkDescriptorSetLayoutBinding lu[4] = {{0, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0}, {1, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0},
    {3, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0}, {4, VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0}};
  VkDescriptorSetLayoutCreateInfo lcu = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 4, .pBindings = lu}; VkDescriptorSetLayout slu; CK(vkCreateDescriptorSetLayout(d, &lcu, 0, &slu));
  if (SET0) plc = (VkPipelineLayoutCreateInfo){VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &slu};
  VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &plc, 0, &pl));

  uint32_t *vs, *fs; size_t vl, fl; if (load("tri.vert.spv", &vs, &vl) || load("tri.frag.spv", &fs, &fl)) return 1;
  VkShaderModuleCreateInfo smc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = vl, .pCode = vs}; VkShaderModule vm, fm; CK(vkCreateShaderModule(d, &smc, 0, &vm)); smc.codeSize = fl; smc.pCode = fs; CK(vkCreateShaderModule(d, &smc, 0, &fm));
  VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = vm, .pName = "main"},
    {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .module = fm, .pName = "main"}};
  VkVertexInputBindingDescription vbd = {0, 48, VK_VERTEX_INPUT_RATE_VERTEX}; VkVertexInputAttributeDescription vad[4]; uint32_t nva = 0; char *va = strdup(VA), *t;
  while ((t = next(&va, ','))) {
    uint32_t l, o; char k[3] = ""; if (nva == 4 || sscanf(t, "%u:%u:%2s", &l, &o, k) != 3) { printf("bad va\n"); return 2; }
    vad[nva++] = (VkVertexInputAttributeDescription){l, 0, !strcmp(k, "4f") ? VK_FORMAT_R32G32B32A32_SFLOAT : !strcmp(k, "2f") ? VK_FORMAT_R32G32_SFLOAT : VK_FORMAT_R16G16B16A16_SFLOAT, o};
  }
  VkPipelineVertexInputStateCreateInfo vis = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO, .vertexBindingDescriptionCount = 1, .pVertexBindingDescriptions = &vbd, .vertexAttributeDescriptionCount = nva, .pVertexAttributeDescriptions = vad};
  VkPipelineInputAssemblyStateCreateInfo ias = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
  VkViewport vp = {0, 0, W, H, 0, 1}; VkRect2D sc = {{0, 0}, {W, H}};
  VkPipelineViewportStateCreateInfo vps = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .pViewports = &vp, .scissorCount = 1, .pScissors = &sc};
  VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .polygonMode = VK_POLYGON_MODE_FILL, .cullMode = VK_CULL_MODE_NONE, .lineWidth = 1};
  VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = VK_SAMPLE_COUNT_1_BIT};
  VkPipelineColorBlendAttachmentState cba[3] = {{BLEND, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, 0xf}, {.colorWriteMask = 0}, {.colorWriteMask = 0}};
  VkPipelineColorBlendStateCreateInfo cbs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = ATT, .pAttachments = cba};
  VkGraphicsPipelineCreateInfo gpc = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .stageCount = 2, .pStages = st, .pVertexInputState = &vis, .pInputAssemblyState = &ias, .pViewportState = &vps,
    .pRasterizationState = &rs, .pMultisampleState = &ms, .pColorBlendState = &cbs, .layout = pl, .renderPass = rp};
  VkPipelineRenderingCreateInfo pri = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = ATT, .pColorAttachmentFormats = fmt}; if (LIVE) { gpc.renderPass = VK_NULL_HANDLE; gpc.pNext = &pri; }
  VkPipeline pi; CK(vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &pi)); printf("PIPELINE ok\n"); fflush(stdout);

  VkBuffer db, sb, vb, rb, ub; void *dp, *sp_, *vp_, *rp_, *up;
  if (mkbuf(pd, d, 24 * SLOT, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT | (SET0 ? VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT : 0), &db, &dp)) return 1;
  float *mx = (float *)((char *)dp + 2 * SLOT); mx[0] = mx[5] = mx[10] = mx[15] = 1; float *tr = (float *)((char *)dp + 3 * SLOT); tr[0] = tr[1] = 1; // vertex slot 2: the matrix; 3: scale, offset
  char *me = strdup(MEM);
  while ((t = next(&me, ','))) {
    uint32_t s, o; char hx[65] = ""; if (sscanf(t, "%u:%u:%64s", &s, &o, hx) != 3 || s > 15 || o + strlen(hx) / 2 > SLOT) { printf("bad mem\n"); return 2; }
    for (size_t i = 0; hx[2 * i] && hx[2 * i + 1]; i++) { char b[3] = {hx[2 * i], hx[2 * i + 1], 0}; ((uint8_t *)dp)[(8 + s) * SLOT + o + i] = (uint8_t)strtoul(b, 0, 16); }
  }
  VkBufferDeviceAddressInfo bai = {VK_STRUCTURE_TYPE_BUFFER_DEVICE_ADDRESS_INFO, .buffer = db}; uint64_t base = vkGetBufferDeviceAddress(d, &bai);
  if (mkbuf(pd, d, 16384, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT, &sb, &sp_)) return 1; memset(sp_, 0xff, 4); // images 0 to 31 are there
  if (mkbuf(pd, d, H * 6 * 48, VK_BUFFER_USAGE_VERTEX_BUFFER_BIT, &vb, &vp_)) return 1;
  for (uint32_t y = 0; y < H; y++) for (int i = 0; i < 6; i++) {
    int r = i == 1 || i == 3 || i == 4, b = i == 2 || i >= 4; char *v = (char *)vp_ + (y * 6 + (uint32_t)i) * 48;
    float f[6] = {r ? 1.f : -1.f, 2.f * (float)(y + (uint32_t)b) / (float)H - 1.f, 0, 1, (float)r, (float)(y + (uint32_t)b) / (float)H}; memcpy(v, f, sizeof f);
    memcpy(v + 32, COL[y < 16 ? y % 8 : (r ? (y + 3) % 8 : y % 8)], 8);
  }
  if (mkbuf(pd, d, W * H * 4, VK_BUFFER_USAGE_TRANSFER_DST_BIT, &rb, &rp_)) return 1;
  if (mkbuf(pd, d, W * H * 4 + 4096, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &ub, &up)) return 1;
#define SWAP(w) (((w) & 0xff00ff00u) | ((w) & 255) << 16 | ((w) >> 16 & 255))
  for (uint32_t y = 0; y < H; y++) for (uint32_t x = 0; x < W; x++) { uint32_t w = texel(x, y); ((uint32_t *)up)[y * W + x] = SWAP(w); }
  for (uint32_t i = 0; i < 1024; i++) ((uint32_t *)up)[W * H + i] = rnd(i | 0x20000);
  VkImage tex[2]; VkImageView tv[2]; uint32_t dim[2][2] = {{W, H}, {32, 32}};
  for (int k = 0; k < 2; k++) if (mkimg(pd, d, VK_FORMAT_B8G8R8A8_UNORM, dim[k][0], dim[k][1], VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT, &tex[k], &tv[k])) return 1;
  VkSamplerCreateInfo sci = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = VK_FILTER_NEAREST, .minFilter = VK_FILTER_NEAREST, .addressModeU = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
    .addressModeV = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .addressModeW = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE};
  VkSampler smp[2]; CK(vkCreateSampler(d, &sci, 0, &smp[0])); sci.addressModeU = sci.addressModeV = sci.addressModeW = VK_SAMPLER_ADDRESS_MODE_REPEAT; CK(vkCreateSampler(d, &sci, 0, &smp[1]));

  VkDescriptorPoolSize ps[6] = {{ty[0], 65536}, {ty[1], 65536}, {VK_DESCRIPTOR_TYPE_SAMPLER, 12000}, {ty[5], 65536}, {ty[6], 65536}, {ty[7], 1}};
  VkDescriptorPoolCreateInfo dpc = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .flags = VK_DESCRIPTOR_POOL_CREATE_UPDATE_AFTER_BIND_BIT, .maxSets = 2, .poolSizeCount = 6, .pPoolSizes = ps};
  VkDescriptorPool dpool; CK(vkCreateDescriptorPool(d, &dpc, 0, &dpool));
  VkDescriptorSetAllocateInfo dsa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = dpool, .descriptorSetCount = 2, .pSetLayouts = sl}; VkDescriptorSet ds[2]; CK(vkAllocateDescriptorSets(d, &dsa, ds));
  VkDescriptorImageInfo dii[2] = {{0, tv[0], VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}, {0, tv[1], VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}}, dsi[2] = {{smp[0], 0, 0}, {smp[1], 0, 0}}; VkDescriptorBufferInfo dbi = {sb, 0, VK_WHOLE_SIZE};
  VkWriteDescriptorSet wr[3] = {{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[1], .dstBinding = 0, .dstArrayElement = 1, .descriptorCount = 2, .descriptorType = ty[0], .pImageInfo = dii},
    {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[1], .dstBinding = 2, .dstArrayElement = 1, .descriptorCount = 2, .descriptorType = ty[2], .pImageInfo = dsi},
    {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[1], .dstBinding = 7, .descriptorCount = 1, .descriptorType = ty[7], .pBufferInfo = &dbi}};
  vkUpdateDescriptorSets(d, 3, wr, 0, 0);
  if (SET0) {
    VkDescriptorPoolSize pu_[2] = {{VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 2}, {VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 2}};
    VkDescriptorPoolCreateInfo dpu = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = 2, .pPoolSizes = pu_}; VkDescriptorPool poolu; CK(vkCreateDescriptorPool(d, &dpu, 0, &poolu));
    VkDescriptorSetAllocateInfo dsu = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = poolu, .descriptorSetCount = 1, .pSetLayouts = &slu}; CK(vkAllocateDescriptorSets(d, &dsu, &ds[0]));
    VkDescriptorImageInfo ci[2] = {{smp[0], tv[0], VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}, {smp[1], tv[1], VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}}; VkDescriptorBufferInfo ubi[2] = {{db, 9 * SLOT, SLOT}, {db, 10 * SLOT, SLOT}};
    VkWriteDescriptorSet wu[4]; for (uint32_t k = 0; k < 4; k++) wu[k] = (VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds[0], .dstBinding = lu[k].binding, .descriptorCount = 1,
      .descriptorType = lu[k].descriptorType, .pImageInfo = k < 2 ? &ci[k] : 0, .pBufferInfo = k < 2 ? 0 : &ubi[k - 2]};
    vkUpdateDescriptorSets(d, 4, wu, 0, 0);
  }

  uint8_t pc[256]; memset(pc, 0, sizeof pc); char *pu = strdup(PUSH);
  while ((t = next(&pu, ','))) {
    uint32_t o, k; char c; if (sscanf(t, "%u:%c:%u", &o, &c, &k) != 3 || o > 248 || k > 15) { printf("bad push\n"); return 2; }
    uint64_t a = base + (c == 'f' ? 8 + k : k) * SLOT - BIAS; uint32_t two[2] = {k, c == 't' ? 80u << 16 : 0};
    if (c == 'v' || c == 'f') memcpy(pc + o, &a, 8); else if (c == 't' || c == 's') memcpy(pc + o, two, 8); else if (c == 'c') memcpy(pc + o, two, 4); else { printf("bad push\n"); return 2; }
  }
  VkCommandPoolCreateInfo cpc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cpc, 0, &cp));
  VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 3}; VkCommandBuffer cb[3]; CK(vkAllocateCommandBuffers(d, &cai, cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe; CK(vkCreateFence(d, &fci, 0, &fe)); VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1};
  vkBeginCommandBuffer(cb[2], &bg);
  for (int k = 0; k < 2; k++) {
    barrier(cb[2], tex[k], VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 0, VK_ACCESS_TRANSFER_WRITE_BIT, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);
    VkBufferImageCopy tc = {k ? W * H * 4 : 0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {dim[k][0], dim[k][1], 1}}; vkCmdCopyBufferToImage(cb[2], ub, tex[k], VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &tc);
    barrier(cb[2], tex[k], VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL, VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT);
  }
  CK(vkEndCommandBuffer(cb[2])); si.pCommandBuffers = &cb[2]; printf("SUBMIT upload\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));

  VkClearValue cv[3]; memset(cv, 0, sizeof cv); for (int k = 0; k < 4; k++) cv[0].color.float32[k] = (float)(CLR >> (24 - 8 * k) & 255) / 255.0f;
  VkRenderPassBeginInfo rbi = {VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, .renderPass = rp, .framebuffer = fb, .renderArea = {{0, 0}, {W, H}}, .clearValueCount = ATT, .pClearValues = cv};
  vkBeginCommandBuffer(cb[0], &bg);
  if (LIVE) {
    VkRenderingAttachmentInfo ra[3]; for (uint32_t k = 0; k < ATT; k++) {
      barrier(cb[0], img[k], VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, 0, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT);
      ra[k] = (VkRenderingAttachmentInfo){VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = view[k], .imageLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, .loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR,
        .storeOp = k ? VK_ATTACHMENT_STORE_OP_DONT_CARE : VK_ATTACHMENT_STORE_OP_STORE, .clearValue = cv[k]};
    }
    VkRenderingInfo ri = {VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = {{0, 0}, {W, H}}, .layerCount = 1, .colorAttachmentCount = ATT, .pColorAttachments = ra}; vkCmdBeginRendering(cb[0], &ri);
  } else vkCmdBeginRenderPass(cb[0], &rbi, VK_SUBPASS_CONTENTS_INLINE);
  vkCmdBindPipeline(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pi);
  vkCmdBindDescriptorSets(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pl, 0, SET0 ? 1 : 2, ds, 0, 0); if (VPE) vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_VERTEX_BIT, 0, VPE, pc);
  if (FPE > FPB) vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_FRAGMENT_BIT, FPB, FPE - FPB, pc + FPB);
  VkDeviceSize off = 0; vkCmdBindVertexBuffers(cb[0], 0, 1, &vb, &off); vkCmdDraw(cb[0], 6 * H, 1, 0, 0);
  if (!LIVE) vkCmdEndRenderPass(cb[0]);
  else {
    vkCmdEndRendering(cb[0]);
    barrier(cb[0], img[0], VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);
  }
  CK(vkEndCommandBuffer(cb[0])); si.pCommandBuffers = &cb[0];
  printf("SUBMIT render\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));
  vkBeginCommandBuffer(cb[1], &bg); VkBufferImageCopy bic = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {W, H, 1}}; vkCmdCopyImageToBuffer(cb[1], img[0], VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, rb, 1, &bic);
  VkBufferMemoryBarrier bb = {VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
    .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .buffer = rb, .size = VK_WHOLE_SIZE};
  vkCmdPipelineBarrier(cb[1], VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 0, 0, 1, &bb, 0, 0); CK(vkEndCommandBuffer(cb[1])); si.pCommandBuffers = &cb[1];
  printf("SUBMIT copy\n"); fflush(stdout); CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull));
  char fn[300]; snprintf(fn, sizeof fn, "o/%s.bgra", NAME); FILE *f = fopen(fn, "wb"); if (!f || fwrite(rp_, 4, W * H, f) != W * H || fclose(f)) { printf("FAIL cannot write %s\n", fn); return 1; }
  uint32_t *px = rp_, h = 2166136261u; for (uint32_t i = 0; i < W * H; i++) h = (h ^ px[i]) * 16777619u;
  printf("WORDS %08x %08x %08x %08x hash %08x\nRESULT PASS\n", px[0], px[108], px[146], px[255], h); fflush(stdout); return 0;
}
