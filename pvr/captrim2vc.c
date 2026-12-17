// captrim2vc: compute variant of captrim2v. Dispatch one EXTERNAL compute SPIR-V module made by iDroid's metal2vulkan
// (an iOS compute pipeline) through the VENDOR Vulkan driver, so vadump_gfx.so captures the vendor's own USC + PDS
// programs and the CDM kick for it (vendor-compiler path, compute). Our own small Vulkan app (not Apple's code).
// Built like captri: aarch64-linux-android33-clang -Wall -Wextra -Werror captrim2vc.c -o captri -lvulkan -lm.
// The SPIR-V (iOS shader) is never in git; it sits in the capture's push/ folder.
//
//   captri dir=D [tg=32]
//   dir   folder with tri.comp.spv: metal2vulkan's module of MPSMatrixCholeskyPivot (the interface below is that one's;
//         runcap.py --list checks for tri.vert.spv / tri.frag.spv, so the capture dir holds empty placeholders of those)
//   tg    threads per threadgroup (x), a power of two 2..1024; threadgroup memory is 4 * tg bytes
// Interface (from the module and metal2vulkan's ComputePipeline meta, runtime-floor profile): set 0 empty, no other
// set; push constants COMPUTE 0..72: u64 buffer 0 @0, buffer 1 @8, buffer 2 @16 (each pushed as address - 0x80000000,
// read at ptr + 0x80000000 + offset), u64 zero address @24 (used raw), uvec2 bounds of buffer 0 @32 and of buffer 1
// @64 as (start, length): an access at byte offset o passes when o + start < length - min(length, 3), else it reads
// through the zero address; start & length == 0xffffffff means "no buffers". Spec constants: 0,1,2 and 5,6,7
// threadgroup size x,y,z (5..7 = WorkgroupSize), 3 threadgroup memory length 0 in bytes, 4 bool (false: local id
// from LocalInvocationId). Needs shaderInt64, bufferDeviceAddress, shaderZeroInitializeWorkgroupMemory.
// What the module does (read from its SPIR-V, one threadgroup): n = buf1 word 0, R = buf1 word 2 (bytes); thread t
// sums x*x of the floats at byte k*R of buf0 for k < n, k = t mod tg; tree sum in threadgroup memory; thread 0 reads
// a = float at byte n*R, v = a - sum; v > 0: stores sqrt(v) there and 0 to buf2 word 0; else stores v and 0xfffffffd.
// Scene: one 4096-byte host-coherent buffer. Case A at 0 (x_k = 1..5 at stride 16 B, a = 119 at byte 80),
// params at 256 (5, 0, 16), status at 384 (0xdeadbeef before); case B at 512 / 768 / 896 with a = 50. Zero area at
// 1024. Two dispatches of one threadgroup in one command buffer, one submit (one KickCDM for vadump).
// Expected: byte 80 = 8.0 (0x41000000), status A 0; byte 512+80 = -5.0 (0xc0a00000), status B 0xfffffffd; every other
// word unchanged. Prints WORDS, RESULT (whole buffer compared).
#include <vulkan/vulkan.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define BIAS 0x80000000ull
#define SZ 4096u

static const char *DIR = ".";
static uint32_t TG = 32;

static int load(const char *name, uint32_t **code, size_t *len) {
  char p[512]; snprintf(p, sizeof p, "%s/%s", DIR, name); FILE *f = fopen(p, "rb"); if (!f) { printf("FAIL cannot open %s\n", p); return 1; }
  *code = malloc(1 << 20); *len = fread(*code, 1, 1 << 20, f); fclose(f); return *len == 0;
}
static int memtype(VkPhysicalDevice pd, uint32_t bits, VkMemoryPropertyFlags want) {
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  for (uint32_t i = 0; i < mp.memoryTypeCount; i++) if ((bits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) return (int)i;
  return -1;
}
static void fill(uint32_t *w, uint32_t base, float a) { // one case: x_k at stride 16 B, a at byte 80, params, status
  float x[5] = {1, 2, 3, 4, 5};
  for (int k = 0; k < 5; k++) memcpy(&w[(base + 16 * k) / 4], &x[k], 4);
  memcpy(&w[(base + 80) / 4], &a, 4);
  w[(base + 256) / 4] = 5; w[(base + 256) / 4 + 1] = 0; w[(base + 256) / 4 + 2] = 16;
  w[(base + 384) / 4] = 0xdeadbeefu;
}

int main(int argc, char **argv) {
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='); if (!e) { printf("usage: see captrim2vc.c\n"); return 2; } *e++ = 0; const char *o = argv[i]; uint32_t v = strtoul(e, 0, 0);
    if (!strcmp(o, "dir")) DIR = e; else if (!strcmp(o, "tg")) TG = v;
    else { printf("unknown option %s\n", o); return 2; }
  }
  if (TG < 2 || TG > 1024 || (TG & (TG - 1))) { printf("bad option value\n"); return 2; }
  printf("CONFIGM2VC tg=%u dir=%s\n", TG, DIR);

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_2};
  VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd);
  VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp);
  printf("DEVICE %s api %u.%u.%u driver 0x%x\n", pp.deviceName, VK_VERSION_MAJOR(pp.apiVersion), VK_VERSION_MINOR(pp.apiVersion), VK_VERSION_PATCH(pp.apiVersion), pp.driverVersion);
  if (pp.apiVersion < VK_API_VERSION_1_2) { printf("FAIL device below Vulkan 1.2\n"); return 7; }

  uint32_t ne = 0; vkEnumerateDeviceExtensionProperties(pd, 0, &ne, 0); VkExtensionProperties *ep = calloc(ne, sizeof *ep); vkEnumerateDeviceExtensionProperties(pd, 0, &ne, ep);
  int has_zi = 0; for (uint32_t i = 0; i < ne; i++) if (!strcmp(ep[i].extensionName, VK_KHR_ZERO_INITIALIZE_WORKGROUP_MEMORY_EXTENSION_NAME)) has_zi = 1;
  int core13 = pp.apiVersion >= VK_API_VERSION_1_3;
  VkPhysicalDeviceZeroInitializeWorkgroupMemoryFeatures hz = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ZERO_INITIALIZE_WORKGROUP_MEMORY_FEATURES};
  VkPhysicalDeviceVulkan12Features h12 = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .pNext = (core13 || has_zi) ? &hz : 0};
  VkPhysicalDeviceFeatures2 hf = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &h12}; vkGetPhysicalDeviceFeatures2(pd, &hf);
  printf("FEATURES int64=%u bda=%u zeroinit=%u (core13=%d ext=%d) maxwg=%u\n", hf.features.shaderInt64, h12.bufferDeviceAddress,
    hz.shaderZeroInitializeWorkgroupMemory, core13, has_zi, pp.limits.maxComputeWorkGroupSize[0]);
  if (!hf.features.shaderInt64 || !h12.bufferDeviceAddress || !hz.shaderZeroInitializeWorkgroupMemory || pp.limits.maxComputeWorkGroupSize[0] < TG) {
    printf("FAIL missing feature\n"); return 7;
  }
  VkPhysicalDeviceZeroInitializeWorkgroupMemoryFeatures ez = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ZERO_INITIALIZE_WORKGROUP_MEMORY_FEATURES, .shaderZeroInitializeWorkgroupMemory = VK_TRUE};
  VkPhysicalDeviceVulkan12Features e12 = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .pNext = &ez, .bufferDeviceAddress = VK_TRUE};
  VkPhysicalDeviceFeatures2 ef = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &e12}; ef.features.shaderInt64 = VK_TRUE;
  const char *exts[1] = {VK_KHR_ZERO_INITIALIZE_WORKGROUP_MEMORY_EXTENSION_NAME};
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &ef, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc,
    .enabledExtensionCount = (!core13 && has_zi) ? 1 : 0, .ppEnabledExtensionNames = exts};
  VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  // metal2vulkan's pipeline layout: set 0 empty, push constants 0..72 compute
  VkDescriptorSetLayoutCreateInfo lc0 = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO};
  VkDescriptorSetLayout sl; CK(vkCreateDescriptorSetLayout(d, &lc0, 0, &sl));
  VkPushConstantRange pcr = {VK_SHADER_STAGE_COMPUTE_BIT, 0, 72};
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &sl, .pushConstantRangeCount = 1, .pPushConstantRanges = &pcr};
  VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &plc, 0, &pl));

  uint32_t *cs; size_t cl; if (load("tri.comp.spv", &cs, &cl)) return 1;
  VkShaderModuleCreateInfo smc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = cl, .pCode = cs}; VkShaderModule cm; CK(vkCreateShaderModule(d, &smc, 0, &cm));
  uint32_t sv[8] = {TG, 1, 1, 4 * TG, 0, TG, 1, 1};
  VkSpecializationMapEntry me[8]; for (uint32_t i = 0; i < 8; i++) me[i] = (VkSpecializationMapEntry){i, 4 * i, 4};
  VkSpecializationInfo spi = {8, me, sizeof sv, sv};
  VkComputePipelineCreateInfo cpc = {VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,
    .stage = {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = cm, .pName = "main", .pSpecializationInfo = &spi}, .layout = pl};
  VkPipeline pi; CK(vkCreateComputePipelines(d, 0, 1, &cpc, 0, &pi)); printf("PIPELINE ok\n"); fflush(stdout);

  // data: one host-coherent device-address buffer
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = SZ, .usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT | VK_BUFFER_USAGE_SHADER_DEVICE_ADDRESS_BIT};
  VkBuffer db; CK(vkCreateBuffer(d, &bc, 0, &db)); VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, db, &mr);
  int mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT); if (mt < 0) { printf("FAIL no host memory\n"); return 1; }
  VkMemoryAllocateFlagsInfo fl = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_FLAGS_INFO, .flags = VK_MEMORY_ALLOCATE_DEVICE_ADDRESS_BIT};
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &fl, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
  VkDeviceMemory dm; void *dp; CK(vkAllocateMemory(d, &ma, 0, &dm)); CK(vkBindBufferMemory(d, db, dm, 0)); CK(vkMapMemory(d, dm, 0, VK_WHOLE_SIZE, 0, &dp));
  uint32_t *w = dp; memset(dp, 0, SZ); fill(w, 0, 119.0f); fill(w, 512, 50.0f);
  uint32_t want[SZ / 4]; memcpy(want, w, SZ);
  float r8 = 8.0f, rm5 = -5.0f; memcpy(&want[80 / 4], &r8, 4); want[384 / 4] = 0; memcpy(&want[(512 + 80) / 4], &rm5, 4); want[(512 + 384) / 4] = 0xfffffffdu;
  VkBufferDeviceAddressInfo bai = {VK_STRUCTURE_TYPE_BUFFER_DEVICE_ADDRESS_INFO, .buffer = db}; uint64_t base = vkGetBufferDeviceAddress(d, &bai);
  printf("BDA 0x%llx\n", (unsigned long long)base);

  VkCommandPoolCreateInfo cpi = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cpi, 0, &cp));
  VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1};
  VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &cai, &cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};
  vkBeginCommandBuffer(cb, &bg); vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pi);
  for (uint32_t c = 0; c < 2; c++) {
    uint8_t pc[72]; memset(pc, 0, sizeof pc); uint64_t o = base + 512 * c;
    uint64_t p0 = o - BIAS, p1 = o + 256 - BIAS, p2 = o + 384 - BIAS, z = base + 1024; uint32_t b0[2] = {0, 256}, b1[2] = {0, 12};
    memcpy(pc + 0, &p0, 8); memcpy(pc + 8, &p1, 8); memcpy(pc + 16, &p2, 8); memcpy(pc + 24, &z, 8); memcpy(pc + 32, b0, 8); memcpy(pc + 64, b1, 8);
    vkCmdPushConstants(cb, pl, VK_SHADER_STAGE_COMPUTE_BIT, 0, 72, pc); vkCmdDispatch(cb, 1, 1, 1);
  }
  VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_SHADER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT};
  vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 1, &mb, 0, 0, 0, 0);
  CK(vkEndCommandBuffer(cb));
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe; CK(vkCreateFence(d, &fci, 0, &fe));
  VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb};
  printf("SUBMIT compute\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull));

  uint32_t ok = 0, bad = 0;
  for (uint32_t i = 0; i < SZ / 4; i++) { if (w[i] == want[i]) ok++; else if (bad++ < 8) printf("BAD byte %u got 0x%08x want 0x%08x\n", 4 * i, w[i], want[i]); }
  printf("WORDS a 0x%08x sa 0x%08x b 0x%08x sb 0x%08x\n", w[80 / 4], w[384 / 4], w[(512 + 80) / 4], w[(512 + 384) / 4]);
  printf("RESULT %s ok=%u bad=%u\n", bad ? "FAIL" : "PASS", ok, bad); fflush(stdout);
  return bad ? 1 : 0;
}
