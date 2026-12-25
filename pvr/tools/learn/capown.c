// capown: a fragment shader compiled by the vendor's driver in iOS's layout of colours, COMPILE ONLY: the pipeline is made and one draw is recorded, pvr_dump() (vastop.so) writes
// the buffers, the process ends. No vkQueueSubmit in the binary. Runs in captri_fstop's place, from a learncap list (`f NAME masks=.. dir=..`).
//   captri_fstop masks=ABC dir=D [any other option is ignored]      ABC: the write masks of the three colours in hex, e.g. f00, 0f0
// As iOS's runtime makes its passes: vkCmdBeginRendering, colours BGRA8, RGBA16F, R32F, all three readable in place (VK_KHR_dynamic_rendering_local_read), no blending.
// Set 0: 0 a texture with its sampler, 2, 5, 6 the colours 0, 1, 2 as input attachments, 3 and 4 uniform buffers, 7 a storage buffer of 128 KiB (with table=1 alone). addr=1: a shader may load through an address that it is given as numbers (bufferDeviceAddress), halves too. A shader uses what it needs. D: tri.vert.spv (its push block as captri's), tri.frag.spv.
#include <vulkan/vulkan.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
__attribute__((weak)) void pvr_dump(void);
static void no(const char *w, int r) { printf("FAIL %s %d\n", w, r); fflush(stdout); _exit(7); }
#define CK(x) do { VkResult r_ = (x); if (r_) no(#x, r_); } while (0)
enum { W = 32, H = 32 };
static VkPhysicalDevice pd; static VkDevice d; static const char *DIR = ".";
static size_t load(const char *name, uint32_t *to, size_t most) { char p[512]; snprintf(p, sizeof p, "%s/%s", DIR, name); FILE *f = fopen(p, "rb"); if (!f) no("cannot open a shader", -8); size_t n = fread(to, 1, most, f); fclose(f); if (!n || n == most) no("shader size", -8); return n; }
static uint32_t memtype(uint32_t bits, VkMemoryPropertyFlags want) { VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return i; no("memory type", -8); return 0; }
static VkImageView image(VkFormat f, VkImageUsageFlags use) {
  VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = f, .extent = {W, H, 1}, .mipLevels = 1, .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = use};
  VkImage i; CK(vkCreateImage(d, &ii, 0, &i)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, i, &mr); VkDeviceMemory m;
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = memtype(mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT)}; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindImageMemory(d, i, m, 0));
  VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = i, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = f, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}}; VkImageView v; CK(vkCreateImageView(d, &vi, 0, &v)); return v; }
static VkBuffer buffer(VkDeviceSize size, VkBufferUsageFlags use) {
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = use}; VkBuffer b; CK(vkCreateBuffer(d, &bc, 0, &b)); VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, b, &mr); VkDeviceMemory m; void *p;
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = memtype(mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT)};
  CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, b, m, 0)); CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, &p)); memset(p, 0, size); return b; }

int main(int argc, char **argv) {
  setvbuf(stdout, 0, _IONBF, 0); uint32_t masks[3] = {15, 0, 0}, nb = 6; int have = 0, addr = 0;
  for (int i = 1; i < argc; i++) { if (!strncmp(argv[i], "dir=", 4)) DIR = argv[i] + 4;
    if (!strcmp(argv[i], "table=1")) nb = 7;
    if (!strcmp(argv[i], "addr=1")) addr = 1;
    if (!strncmp(argv[i], "masks=", 6)) { char h[2] = {0}; if (strlen(argv[i] + 6) != 3) no("masks", -8); for (int k = 0; k < 3; k++) { h[0] = argv[i][6 + k]; masks[k] = strtoul(h, 0, 16); } have = 1; } }
  if (!have) no("no masks", -8);
  static uint32_t code[2][65536]; size_t len[2] = {load("tri.vert.spv", code[0], sizeof code[0]), load("tri.frag.spv", code[1], sizeof code[1])};
  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3}; VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai}; VkInstance in; CK(vkCreateInstance(&ic, 0, &in));
  uint32_t n = 1; vkEnumeratePhysicalDevices(in, &n, &pd); if (!n) no("no device", -8);
  // The local read's structure is newer than the NDK's header.
  static struct { VkStructureType sType; void *pNext; VkBool32 localRead; } lr = {(VkStructureType)1000232000, 0, 0};
  VkPhysicalDeviceBufferDeviceAddressFeatures bda = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_BUFFER_DEVICE_ADDRESS_FEATURES}; if (addr) lr.pNext = &bda;
  VkPhysicalDeviceDynamicRenderingFeatures dr = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES, .pNext = &lr}; VkPhysicalDeviceShaderFloat16Int8Features f16 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_FLOAT16_INT8_FEATURES, .pNext = &dr};
  VkPhysicalDevice16BitStorageFeatures s16 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES, .pNext = &f16}; VkPhysicalDeviceFeatures2 fe = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &s16}; vkGetPhysicalDeviceFeatures2(pd, &fe);
  if (!lr.localRead || !dr.dynamicRendering || !f16.shaderFloat16 || !s16.uniformAndStorageBuffer16BitAccess || !fe.features.independentBlend || ((nb == 7 || addr) && !s16.storageBuffer16BitAccess) || (addr && !bda.bufferDeviceAddress)) no("a feature is missing", -8);
  VkPhysicalDeviceFeatures only = {.independentBlend = VK_TRUE, .shaderInt16 = fe.features.shaderInt16}; f16.shaderInt8 = 0; if (nb == 6 && !addr) s16.storageBuffer16BitAccess = 0;
  bda.bufferDeviceAddressCaptureReplay = 0; bda.bufferDeviceAddressMultiDevice = 0; s16.storagePushConstant16 = 0; s16.storageInputOutput16 = 0; const char *ext[1] = {"VK_KHR_dynamic_rendering_local_read"}; float pr = 1;
  VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &s16, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc, .enabledExtensionCount = 1, .ppEnabledExtensionNames = ext, .pEnabledFeatures = &only}; CK(vkCreateDevice(pd, &dc, 0, &d));

  VkFormat fmt[3] = {VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R16G16B16A16_SFLOAT, VK_FORMAT_R32_SFLOAT}; VkImageView view[3];
  for (int i = 0; i < 3; i++) view[i] = image(fmt[i], VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT);
  VkImageView tex = image(VK_FORMAT_B8G8R8A8_UNORM, VK_IMAGE_USAGE_SAMPLED_BIT); VkBuffer ub = buffer(256, VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT), bb = buffer(256, VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT), tb = nb == 7 ? buffer(131072, VK_BUFFER_USAGE_STORAGE_BUFFER_BIT) : 0;
  VkSamplerCreateInfo sc = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = VK_FILTER_LINEAR, .minFilter = VK_FILTER_LINEAR, .addressModeU = 2, .addressModeV = 2, .addressModeW = 2}; VkSampler sm; CK(vkCreateSampler(d, &sc, 0, &sm));
  static const uint32_t at[7] = {0, 2, 5, 6, 3, 4, 7}; VkDescriptorSetLayoutBinding lb[7];
  for (uint32_t i = 0; i < nb; i++) lb[i] = (VkDescriptorSetLayoutBinding){at[i], i == 0 ? VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER : i < 4 ? VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT : i < 6 ? VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER : VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0};
  VkDescriptorSetLayoutCreateInfo slc = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = nb, .pBindings = lb}; VkDescriptorSetLayout sl; CK(vkCreateDescriptorSetLayout(d, &slc, 0, &sl));
  VkDescriptorPoolSize ps[4] = {{VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1}, {VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 3}, {VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, 2}, {VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1}}; VkDescriptorPoolCreateInfo pci = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = nb == 7 ? 4 : 3, .pPoolSizes = ps};
  VkDescriptorPool dp; CK(vkCreateDescriptorPool(d, &pci, 0, &dp)); VkDescriptorSetAllocateInfo dsa = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = dp, .descriptorSetCount = 1, .pSetLayouts = &sl}; VkDescriptorSet ds; CK(vkAllocateDescriptorSets(d, &dsa, &ds));
  VkDescriptorImageInfo di[4] = {{sm, tex, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}, {0, view[0], VK_IMAGE_LAYOUT_GENERAL}, {0, view[1], VK_IMAGE_LAYOUT_GENERAL}, {0, view[2], VK_IMAGE_LAYOUT_GENERAL}}; VkDescriptorBufferInfo db[3] = {{ub, 0, 256}, {bb, 0, 256}, {tb, 0, 131072}}; VkWriteDescriptorSet w[7];
  for (uint32_t i = 0; i < nb; i++) w[i] = (VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds, .dstBinding = at[i], .descriptorCount = 1, .descriptorType = lb[i].descriptorType, .pImageInfo = i < 4 ? &di[i] : 0, .pBufferInfo = i < 4 ? 0 : &db[i - 4]};
  vkUpdateDescriptorSets(d, nb, w, 0, 0); VkPushConstantRange pcr = {VK_SHADER_STAGE_VERTEX_BIT, 0, 32};
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &sl, .pushConstantRangeCount = 1, .pPushConstantRanges = &pcr}; VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &plc, 0, &pl));
  VkPipelineShaderStageCreateInfo st[2]; for (int i = 0; i < 2; i++) { VkShaderModuleCreateInfo smc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = len[i], .pCode = code[i]}; VkShaderModule mo; CK(vkCreateShaderModule(d, &smc, 0, &mo));
    st[i] = (VkPipelineShaderStageCreateInfo){VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = i ? VK_SHADER_STAGE_FRAGMENT_BIT : VK_SHADER_STAGE_VERTEX_BIT, .module = mo, .pName = "main"}; }
  VkPipelineVertexInputStateCreateInfo vis = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO}; VkPipelineInputAssemblyStateCreateInfo ias = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
  VkViewport vp = {0, 0, W, H, 0, 1}; VkRect2D all = {{0, 0}, {W, H}}; VkPipelineViewportStateCreateInfo vps = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .pViewports = &vp, .scissorCount = 1, .pScissors = &all};
  VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .polygonMode = VK_POLYGON_MODE_FILL, .cullMode = VK_CULL_MODE_NONE, .lineWidth = 1};
  VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = VK_SAMPLE_COUNT_1_BIT};
  VkPipelineColorBlendAttachmentState cba[3] = {{.colorWriteMask = masks[0]}, {.colorWriteMask = masks[1]}, {.colorWriteMask = masks[2]}}; VkPipelineColorBlendStateCreateInfo cbs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = 3, .pAttachments = cba};
  VkPipelineRenderingCreateInfo prc = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = 3, .pColorAttachmentFormats = fmt};
  VkGraphicsPipelineCreateInfo gpc = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .pNext = &prc, .stageCount = 2, .pStages = st, .pVertexInputState = &vis, .pInputAssemblyState = &ias, .pViewportState = &vps, .pRasterizationState = &rs, .pMultisampleState = &ms, .pColorBlendState = &cbs, .layout = pl};
  VkPipeline pi; CK(vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &pi));

  VkCommandPoolCreateInfo cpc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cpc, 0, &cp)); VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1};
  VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &cai, &cb)); VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; CK(vkBeginCommandBuffer(cb, &bg));
  PFN_vkCmdBeginRendering begin = (PFN_vkCmdBeginRendering)vkGetDeviceProcAddr(d, "vkCmdBeginRendering"); PFN_vkCmdEndRendering end = (PFN_vkCmdEndRendering)vkGetDeviceProcAddr(d, "vkCmdEndRendering"); if (!begin || !end) no("no vkCmdBeginRendering", -8);
  VkRenderingAttachmentInfo ra[3]; for (int i = 0; i < 3; i++) ra[i] = (VkRenderingAttachmentInfo){VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = view[i], .imageLayout = VK_IMAGE_LAYOUT_GENERAL, .loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR, .storeOp = VK_ATTACHMENT_STORE_OP_STORE};
  VkRenderingInfo ri = {VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = all, .layerCount = 1, .colorAttachmentCount = 3, .pColorAttachments = ra}; begin(cb, &ri); vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_GRAPHICS, pi);
  vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_GRAPHICS, pl, 0, 1, &ds, 0, 0); struct { float v[6]; int32_t n, pad; } pc = {{-1, -1, 3, -1, -1, 3}, 1, 0}; vkCmdPushConstants(cb, pl, VK_SHADER_STAGE_VERTEX_BIT, 0, 32, &pc); vkCmdDraw(cb, 3, 1, 0, 0); end(cb); CK(vkEndCommandBuffer(cb));
  if (!pvr_dump) no("vastop.so is not loaded", -8);
  pvr_dump(); printf("OWN masks %x%x%x\nCOMPILED (no submit)\n", masks[0], masks[1], masks[2]); _exit(0); }
