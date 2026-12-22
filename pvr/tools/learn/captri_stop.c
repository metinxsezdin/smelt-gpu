// captri_stop: captri5.c (vertex push constants, second attribute) that ends where its render submit would be: the pipelines are
// compiled and the draw is recorded, pvr_dump() (vastop.so) writes the buffers, the process exits. No vkQueueSubmit in the binary.
// Only for jobs without a texture (their first submit is the upload).
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <unistd.h>
__attribute__((weak)) void pvr_dump(void);
static VkResult learn_stop(void) { if (pvr_dump) pvr_dump(); printf("COMPILED (no submit)\n"); fflush(stdout); _exit(0); }
#define vkQueueSubmit(q, n, s, f) learn_stop()
#include "../../captri5.c"
