// learncap: runs a list of shaders in one runcap.py job (push/captri of a learn batch; pvr/tools/learn, SOLVER-NOTES).
//   captri list=FILE dir=...     FILE lines:  c NAME SPV [f16]     compute shader, COMPILE ONLY
//                                             t NAME SPV           compute shader with two 2D textures (bindings 1, 2), COMPILE ONLY
//                                             g NAME ARG...        ./captri_gfx ARG... (a vendor draw)
//                                             v NAME ARG...        ./captri_v ARG... (a vendor draw, vertex shader tests)
//                                             p NAME ARG...        ./captri_stop ARG... with vastop.so: vertex tests, COMPILE ONLY
//                                             f NAME ARG...        ./captri_fstop ARG... the same for fragment tests
// One fresh child process per line, so every dump has the memory layout the program finder expects.
// c lines: comp.c unchanged up to its vkQueueSubmit, which is replaced by "stop here": the vendor driver compiles the
//          shader and records one dispatch, the GPU-shared memory of the process is dumped to o/NAME.bin (dumpsmall.c
//          format, trailing zero pages of a mapping left out), and the process ends. No vkQueueSubmit call is made.
// g, v lines: an existing captri build with vadump_gfx.so (as runcap.py mode va): these submit a vendor draw.
// A child that hangs (alarm) or loses the device (FAIL ... -4) stops the list with exit 124; so does a graphics child
// killed by a signal. Every FAIL line of a child is repeated in the job output for runcap.py.
#define _GNU_SOURCE
#include <vulkan/vulkan.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>

static int F16;
static VkResult learn_stop(void) { printf("COMPILED (no submit)\n"); fflush(stdout); _exit(0); }
static VkResult learn_device(VkPhysicalDevice pd, const VkDeviceCreateInfo *ci, const VkAllocationCallbacks *a, VkDevice *d) {
  if (!F16) return vkCreateDevice(pd, ci, a, d);
  VkPhysicalDevice16BitStorageFeatures s = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES};
  VkPhysicalDeviceShaderFloat16Int8Features f = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_FLOAT16_INT8_FEATURES, .pNext = &s};
  VkPhysicalDeviceFeatures2 q = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &f}; vkGetPhysicalDeviceFeatures2(pd, &q);
  if (!f.shaderFloat16 || !s.storageBuffer16BitAccess || !q.features.shaderInt16) { printf("SKIP f16=%u s16=%u i16=%u\n", f.shaderFloat16, s.storageBuffer16BitAccess, q.features.shaderInt16); fflush(stdout); _exit(3); }
  static const char *ext[] = {"VK_KHR_shader_float16_int8"};
  static VkPhysicalDeviceFeatures on; on.shaderInt16 = 1; f.shaderInt8 = 0; s.uniformAndStorageBuffer16BitAccess = s.storagePushConstant16 = s.storageInputOutput16 = 0;
  VkDeviceCreateInfo c = *ci; c.pNext = &f; c.enabledExtensionCount = 1; c.ppEnabledExtensionNames = ext; c.pEnabledFeatures = &on;
  return vkCreateDevice(pd, &c, a, d);
}
#define vkQueueSubmit(q, n, s, f) learn_stop()
#define vkCreateDevice(pd, ci, a, d) learn_device(pd, ci, a, d)
#define main comp_main
#include "../../comp.c"
#undef main

void pvr_dump(void) { // dumpsmall.c dump(): every GPU-shared mapping <= 64 KiB as "address size" + bytes
  FILE *f = fopen("/proc/self/maps", "r"); int o = open(getenv("PVRDUMP"), O_WRONLY | O_CREAT | O_TRUNC, 0644); char l[600]; static uint32_t b[16384];
  while (f && o >= 0 && fgets(l, sizeof l, f)) { uint64_t a, e; char pr[8];
    if (sscanf(l, "%lx-%lx %7s", &a, &e, pr) != 3 || pr[0] != 'r' || !strstr(l, "renderD") || e - a > 65536) continue;
    uint64_t n = (e - a) / 4; for (uint64_t k = 0; k < n; k++) b[k] = ((volatile uint32_t *)a)[k];
    while (n >= 1024) { uint64_t k = n - 1024; while (k < n && !b[k]) k++; if (k < n) break; n -= 1024; }
    uint64_t h[2] = {a, n * 4}; if (write(o, h, 16) != 16 || write(o, b, n * 4) != (ssize_t)(n * 4)) printf("SHORT WRITE\n"); }
  if (f) fclose(f);
  if (o >= 0) close(o);
}

// comp.c with two sampled images: same shell (storage buffer at binding 0), ends before any submit
static int tex_main(const char *spv) {
  static uint32_t code[65536]; FILE *f = fopen(spv, "rb"); if (!f) return 5;
  size_t cs = fread(code, 1, sizeof code, f); fclose(f);
  VkApplicationInfo ai = {.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_1}; VkInstanceCreateInfo ic = {.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd);
  float pr = 1; VkDeviceQueueCreateInfo qc = {.sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {.sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc}; VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d));
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
  VkBufferCreateInfo bc = {.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = 4096, .usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT}; VkBuffer b; CK(vkCreateBuffer(d, &bc, 0, &b));
  VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, b, &mr); uint32_t mt = 0; while (mt < mp.memoryTypeCount && !((mr.memoryTypeBits >> mt & 1) && (mp.memoryTypes[mt].propertyFlags & 6) == 6)) mt++;
  VkMemoryAllocateInfo ma = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = mt}; VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, b, m, 0));
  VkImageView iv[2]; VkSampler sa;
  VkSamplerCreateInfo sc = {.sType = VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = VK_FILTER_LINEAR, .minFilter = VK_FILTER_LINEAR, .addressModeU = 2, .addressModeV = 2, .addressModeW = 2, .maxLod = 4}; CK(vkCreateSampler(d, &sc, 0, &sa));
  for (int k = 0; k < 2; k++) {
    VkImageCreateInfo im = {.sType = VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = VK_FORMAT_R8G8B8A8_UNORM, .extent = {16, 16, 1}, .mipLevels = 5, .arrayLayers = 1,
      .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT};
    VkImage i; CK(vkCreateImage(d, &im, 0, &i)); vkGetImageMemoryRequirements(d, i, &mr); mt = 0; while (mt < mp.memoryTypeCount && !(mr.memoryTypeBits >> mt & 1)) mt++;
    ma.allocationSize = mr.size; ma.memoryTypeIndex = mt; CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindImageMemory(d, i, m, 0));
    VkImageViewCreateInfo vc = {.sType = VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = i, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = im.format, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 5, 0, 1}}; CK(vkCreateImageView(d, &vc, 0, &iv[k])); }
  VkDescriptorSetLayoutBinding lb[3] = {{0, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1, VK_SHADER_STAGE_COMPUTE_BIT, 0}, {1, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, VK_SHADER_STAGE_COMPUTE_BIT, 0}, {2, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, VK_SHADER_STAGE_COMPUTE_BIT, 0}};
  VkDescriptorSetLayoutCreateInfo lc = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 3, .pBindings = lb}; VkDescriptorSetLayout dl; CK(vkCreateDescriptorSetLayout(d, &lc, 0, &dl));
  VkPipelineLayoutCreateInfo pl = {.sType = VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1, .pSetLayouts = &dl}; VkPipelineLayout la; CK(vkCreatePipelineLayout(d, &pl, 0, &la));
  VkShaderModuleCreateInfo mc = {.sType = VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = cs, .pCode = code}; VkShaderModule sm; CK(vkCreateShaderModule(d, &mc, 0, &sm));
  VkComputePipelineCreateInfo cc = {.sType = VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO, .stage = {.sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = sm, .pName = "main"}, .layout = la}; VkPipeline pi; CK(vkCreateComputePipelines(d, 0, 1, &cc, 0, &pi));
  VkDescriptorPoolSize ps[2] = {{VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1}, {VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 2}}; VkDescriptorPoolCreateInfo dp = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = 2, .pPoolSizes = ps}; VkDescriptorPool po; CK(vkCreateDescriptorPool(d, &dp, 0, &po));
  VkDescriptorSetAllocateInfo da = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = po, .descriptorSetCount = 1, .pSetLayouts = &dl}; VkDescriptorSet ds; CK(vkAllocateDescriptorSets(d, &da, &ds));
  VkDescriptorBufferInfo bi = {b, 0, VK_WHOLE_SIZE}; VkDescriptorImageInfo ii[2] = {{sa, iv[0], VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}, {sa, iv[1], VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}}; VkWriteDescriptorSet w[3] = {{.sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = &bi}};
  for (uint32_t k = 0; k < 2; k++) w[1 + k] = (VkWriteDescriptorSet){.sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = ds, .dstBinding = 1 + k, .descriptorCount = 1, .descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, .pImageInfo = &ii[k]};
  vkUpdateDescriptorSets(d, 3, w, 0, 0);
  VkCommandPoolCreateInfo pc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &pc, 0, &cp)); VkCommandBufferAllocateInfo ca = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 1}; VkCommandBuffer cb; CK(vkAllocateCommandBuffers(d, &ca, &cb));
  VkCommandBufferBeginInfo bg = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; vkBeginCommandBuffer(cb, &bg); vkCmdBindPipeline(cb, VK_PIPELINE_BIND_POINT_COMPUTE, pi); vkCmdBindDescriptorSets(cb, VK_PIPELINE_BIND_POINT_COMPUTE, la, 0, 1, &ds, 0, 0); vkCmdDispatch(cb, 32, 1, 1); CK(vkEndCommandBuffer(cb));
  pvr_dump(); learn_stop(); return 0;
}

static int child(char **t, int n) { // in the forked process
  char out[300]; snprintf(out, sizeof out, "o/%s.out", t[1]); int fd = open(out, O_WRONLY | O_CREAT | O_TRUNC, 0644); dup2(fd, 1); dup2(fd, 2); close(fd);
  if (t[0][0] == 'c' || t[0][0] == 't') { char bin[300]; snprintf(bin, sizeof bin, "o/%s.bin", t[1]); setenv("PVRDUMP", bin, 1); F16 = n > 3 && !strcmp(t[3], "f16");
    if (access(t[2], R_OK)) return 5;
    char *av[] = {"comp", t[2], 0}; alarm(8); int r = t[0][0] == 't' ? tex_main(t[2]) : comp_main(2, av); fflush(stdout); return r; }
  char va[300]; snprintf(va, sizeof va, "o/%s.va", t[1]); int p = t[0][0] == 'p' || t[0][0] == 'f'; setenv("LD_PRELOAD", p ? "./vastop.so" : "./vadump_gfx.so", 1); setenv("VADUMP", va, 1);
  for (int i = 2; i < n; i++) if (!strncmp(t[i], "bit8=", 5) || !strncmp(t[i], "c0only=", 7) || !strncmp(t[i], "dyn=", 4) || !strncmp(t[i], "tgt=", 4) || !strncmp(t[i], "f016=", 5) || !strncmp(t[i], "inst=", 5) || !strncmp(t[i], "rec=", 4)) {
    setenv(t[i][0] == 'b' ? "LEARN_8BIT" : t[i][0] == 'd' ? "LEARN_DYN" : t[i][0] == 't' ? "LEARN_TGT" : t[i][0] == 'f' ? "LEARN_F016" : t[i][0] == 'i' ? "LEARN_INST" : t[i][0] == 'r' ? "LEARN_REC" : "LEARN_C0", strchr(t[i], '=') + 1, 1); for (int j = i; j < n - 1; j++) t[j] = t[j + 1]; n--; i--; }
  t[1] = t[0][0] == 'f' ? "./captri_fstop" : p ? "./captri_stop" : t[0][0] == 'v' ? "./captri_v" : "./captri_gfx"; t[n] = 0; alarm(20); execv(t[1], t + 1); return 6;
}

// captri prints "FAIL call code" and exits 1 on a Vulkan error: echo it, so that runcap.py sees it. -> 0 none, 1 other, 2 device lost
static int failed(const char *name) {
  char p[300], l[600]; snprintf(p, sizeof p, "o/%s.out", name); FILE *f = fopen(p, "r"); int r = f ? 0 : 1;
  while (f && fgets(l, sizeof l, f)) if (strstr(l, "FAIL")) { l[strcspn(l, "\n")] = 0; printf("%s: %s\n", name, l); if (r < 1) r = 1; if (strstr(l, " -4")) r = 2; }
  if (f) fclose(f);
  return r;
}

int main(int c, char **a) {
  const char *list = 0; for (int i = 1; i < c; i++) if (!strncmp(a[i], "list=", 5)) list = a[i] + 5;
  FILE *f = list ? fopen(list, "r") : 0; if (!f) { printf("FAIL no list\n"); return 2; }
  // the whole list is read before the first fork: a crashing child could otherwise move the shared file offset back
  static char all[65536]; size_t len = fread(all, 1, sizeof all - 1, f); fclose(f); all[len] = 0;
  chmod("captri_gfx", 0755); chmod("captri_v", 0755); chmod("captri_stop", 0755); chmod("captri_fstop", 0755); int ok = 0, bad = 0; char *ls = 0;
  for (char *l = strtok_r(all, "\n", &ls); l; l = strtok_r(0, "\n", &ls)) { char *t[40], *s = 0; int n = 0; for (char *p = strtok_r(l, " ", &s); p && n < 39; p = strtok_r(0, " ", &s)) t[n++] = p;
    if (n < 2 || t[0][0] == '#') continue;
    char name[200]; snprintf(name, sizeof name, "%s", t[1]); int gfx = t[0][0] == 'g' || t[0][0] == 'v'; char t0 = t[0][0]; fflush(stdout);
    pid_t p = fork(); if (!p) _exit(child(t, n));
    int st = 0; if (p < 0 || waitpid(p, &st, 0) != p) { printf("FAIL fork %s\n", name); return 124; }
    if (gfx || t0 == 'p' || t0 == 'f') { char va[300]; snprintf(va, sizeof va, "o/%s.va", name); unlink(va); } // only .va.ta3d is read
    int sig = WIFSIGNALED(st) ? WTERMSIG(st) : 0, ex = WIFEXITED(st) ? WEXITSTATUS(st) : -1;
    if (sig == SIGALRM || (sig && gfx)) { printf("RESULT STOP %s signal %d\n", name, sig); return 124; }
    int fl = failed(name); if (fl == 2) { printf("RESULT STOP %s device lost\n", name); return 124; }
    if (sig || ex || fl) { bad++; printf("NOTE %s exit %d signal %d\n", name, ex, sig); } else ok++; }
  printf("RESULT LIST %s ok=%d bad=%d\n", list, ok, bad); return bad ? 1 : 0;
}
