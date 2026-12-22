// learncap: runs a list of shaders in one runcap.py job (push/captri of a learn batch; pvr/tools/learn, SOLVER-NOTES).
//   captri list=FILE dir=...     FILE lines:  c NAME SPV [f16]     compute shader, COMPILE ONLY
//                                             g NAME ARG...        fragment shader: ./captri_gfx ARG... (a vendor draw)
// One fresh child process per line, so every dump has the memory layout the program finder expects.
// c lines: comp.c unchanged up to its vkQueueSubmit, which is replaced by "stop here": the vendor driver compiles the
//          shader and records one dispatch, the GPU-shared memory of the process is dumped to o/NAME.bin (dumpsmall.c
//          format, trailing zero pages of a mapping left out), and the process ends. No vkQueueSubmit call is made.
// g lines: the existing captri build with vadump_gfx.so (as runcap.py mode va): this one submits a vendor draw.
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

static int child(char **t, int n) { // in the forked process
  char out[300]; snprintf(out, sizeof out, "o/%s.out", t[1]); int fd = open(out, O_WRONLY | O_CREAT | O_TRUNC, 0644); dup2(fd, 1); dup2(fd, 2); close(fd);
  if (t[0][0] == 'c') { char bin[300]; snprintf(bin, sizeof bin, "o/%s.bin", t[1]); setenv("PVRDUMP", bin, 1); F16 = n > 3 && !strcmp(t[3], "f16");
    if (access(t[2], R_OK)) return 5;
    char *av[] = {"comp", t[2], 0}; alarm(8); int r = comp_main(2, av); fflush(stdout); return r; }
  char va[300]; snprintf(va, sizeof va, "o/%s.va", t[1]); setenv("LD_PRELOAD", "./vadump_gfx.so", 1); setenv("VADUMP", va, 1);
  t[1] = "./captri_gfx"; t[n] = 0; alarm(20); execv(t[1], t + 1); return 6;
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
  chmod("captri_gfx", 0755); int ok = 0, bad = 0; char *ls = 0;
  for (char *l = strtok_r(all, "\n", &ls); l; l = strtok_r(0, "\n", &ls)) { char *t[40], *s = 0; int n = 0; for (char *p = strtok_r(l, " ", &s); p && n < 39; p = strtok_r(0, " ", &s)) t[n++] = p;
    if (n < 2 || t[0][0] == '#') continue;
    char name[200]; snprintf(name, sizeof name, "%s", t[1]); int gfx = t[0][0] == 'g'; fflush(stdout);
    pid_t p = fork(); if (!p) _exit(child(t, n));
    int st = 0; if (p < 0 || waitpid(p, &st, 0) != p) { printf("FAIL fork %s\n", name); return 124; }
    if (gfx) { char va[300]; snprintf(va, sizeof va, "o/%s.va", name); unlink(va); } // only .va.ta3d is read
    int sig = WIFSIGNALED(st) ? WTERMSIG(st) : 0, ex = WIFEXITED(st) ? WEXITSTATUS(st) : -1;
    if (sig == SIGALRM || (sig && gfx)) { printf("RESULT STOP %s signal %d\n", name, sig); return 124; }
    int fl = failed(name); if (fl == 2) { printf("RESULT STOP %s device lost\n", name); return 124; }
    if (sig || ex || fl) { bad++; printf("NOTE %s exit %d signal %d\n", name, ex, sig); } else ok++; }
  printf("RESULT LIST %s ok=%d bad=%d\n", list, ok, bad); return bad ? 1 : 0;
}
