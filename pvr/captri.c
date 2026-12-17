// captri: one offscreen render (triangle) through the VENDOR Vulkan driver, for capturing the render submit
// (130.10 RGXKickTA3D2) with fulllog_gfx.c / vadump_gfx.c. No window, no swapchain.
//
//   captri [colour=0xff0000ff] [pos=0] [size=32] [width=] [height=] [tris=1] [vb=0] [depth=0] [clear=0]
//          [tiling=optimal] [format=rgba8] [storage=0] [mutable=0] [host=0] [dir=.]   (+ batch-4 options below)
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
// Batch-4 options (textures, blending, scissor, several draws, index buffer, vertex formats; sh/gentex.py). With none
// of them given, the Vulkan calls are exactly the ones made before these options existed.
//   Sampled image (set 0 binding 0, combined image sampler, fragment stage; tri.frag.spv must declare it):
//   tex      1: create, fill and bind the sampled image. It is filled by its own submit ("SUBMIT upload") before the
//            render submit (staging buffer + vkCmdCopyBufferToImage, or written through a map with texhost=1).
//   texw/texh  size (default 1x1)        texfmt   rgba8 (default) | bgra8 | r8
//   textiling optimal (default) | linear texhost 1: host-visible linear image written directly (needs textiling=linear)
//   texmap   1 (default): map the image memory when its type is host-visible, so vadump/fulllog see it; 0: do not
//   filter   nearest (default) | linear (mag and min; mipmap mode nearest, one level)
//   addr     0 repeat (default), 1 mirrored repeat, 2 clamp to edge, 3 clamp to border (border opaque white)
//   pattern  solid (default: every texel = texcol, R,G,B,A bytes like colour) | grad: texel (x, y) =
//            R (16 + 32x) & 255, G (16 + 32y) & 255, B (8x + 3y + 64) & 255, A 255 (r8 stores only R)
//   texcol   solid texel, default 0xc3965a21
//   Checking:
//   expect   the word covered pixels must hold (default: `colour`, or the blend of it computed here). For draws=2 only
//            the pixels covered by the LAST draw use it
//   check    tex: covered pixel (x, y) must hold texel (floor((x+.5) * texw / W), floor((y+.5) * texh / H)) as R,G,B,A
//            (r8: R,0,0,255); for a shader sampling at gl_FragCoord.xy / (W, H), nearest
//   tol      accept a per-byte difference up to tol (default 0); prints the largest difference seen
//   Blending (applies to the last draw only; earlier draws are opaque):
//   blend    0 off (default), 1 src-alpha over (rgb: SRC_ALPHA, ONE_MINUS_SRC_ALPHA; a: ONE, ONE_MINUS_SRC_ALPHA),
//            2 additive (ONE, ONE). Expected word computed here as round(255 * (s*fs + d*fd)) clamped, unless expect=
//   Scissor: scx, scy, scw, sch (pixels; default the whole target); dynsc 1: scissor as dynamic state (vkCmdSetScissor)
//   draws    2: a second draw in the same render pass, triangle base pos2 (default 3), colour colour2 (default 0xff00ff00)
//            (vb=1: its vertices follow the first draw's in the buffer, firstVertex = 3*tris)
//   index    16 or 32: vkCmdDrawIndexed with a host-visible index buffer holding the vertex numbers in reverse order
//   Vertex buffer layout (vb=1; tri_vb.vert.spv from dir must match):
//   vcomp    2 (default, R32G32_SFLOAT), 3 (R32G32B32, z = 0.5 in the buffer), 4 (R32G32B32A32, z 0.5, w 1.0)
//   vstride  bytes per vertex (default 4*vcomp, or 16 with vattr2=1)     voff  attribute offset in the record (default 0)
//   vloc     attribute location (default 0)
//   vattr2   1: second attribute, location vloc+1, R32G32_SFLOAT, zeros, at offset voff+8 of the same record;
//            2: same but from binding 1, its own buffer of zeros (stride 8)
//   vrate    1: binding 0 has input rate INSTANCE (one record, instanceCount 1): degenerate, nothing drawn expected
//   pc3      1: vertex push range 0..48 = three vec4 positions (x, y, 0.5, 1), fragment range at 48..64 (tri.frag must
//            use offset 48); vb=0, tris=1, draws=1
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
// batch 4
static uint32_t TEX = 0, TW = 1, TH = 1, TFMT = 0, TLIN = 0, THOST = 0, TMAP = 1, TFILT = 0, TADDR = 0, TPAT = 0, TCOL = 0xc3965a21u;
static uint32_t EXPECT = 0, HAVE_EXPECT = 0, CHECKTEX = 0, TOL = 0, BLEND = 0, SCX = 0, SCY = 0, SCW = 0, SCH = 0, HAVE_SC = 0, DYNSC = 0;
static uint32_t DRAWS = 1, POS2 = 3, COLOUR2 = 0xff00ff00u, INDEX = 0, VCOMP = 2, VSTRIDE = 0, VOFF = 0, VLOC = 0, VATTR2 = 0, VRATE = 0, PC3 = 0;
static int NEWOPT = 0;
static uint32_t swaprb(uint32_t w) { return (w & 0xff00ff00u) | (w >> 16 & 0xff) | (w & 0xff) << 16; }
static const char *DIR = ".";
static const float BASE[4][6] = {
  {-0.5f, 0.5f, 0.5f, 0.5f, 0.0f, -0.5f},   // centred (Vulkan NDC: y = -1 is the top row)
  {-1.0f, -1.0f, 0.0f, -1.0f, -1.0f, 0.0f}, // top-left quadrant
  {-1.0f, -1.0f, 3.0f, -1.0f, -1.0f, 3.0f}, // covers the whole target
  {0.0f, -1.0f, 1.0f, -1.0f, 1.0f, 1.0f},   // right half, upper-right triangle
};

// Same banding formula as tri.vert.
static void vertexp(uint32_t pos, uint32_t t, int k, float *x, float *y) {
  *x = BASE[pos][2 * k]; *y = ((BASE[pos][2 * k + 1] + 1.0f) * 0.5f + (float)t) / (float)TRIS * 2.0f - 1.0f;
}
static void vertex(uint32_t t, int k, float *x, float *y) { vertexp(POS, t, k, x, y); }

// 1 = surely covered, 0 = surely not, -1 = on an edge (not checked).
static int coveredp(uint32_t pos, float px, float py) {
  int any_edge = 0;
  for (uint32_t t = 0; t < TRIS; t++) {
    float vx[3], vy[3];
    for (int k = 0; k < 3; k++) { vertexp(pos, t, k, &vx[k], &vy[k]); vx[k] = (vx[k] + 1) * 0.5f * W; vy[k] = (vy[k] + 1) * 0.5f * H; }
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
static int covered(float px, float py) { return coveredp(POS, px, py); }

// Texel of the known pattern as R,G,B,A bytes (word 0xAABBGGRR), before format conversion.
static uint32_t texel(uint32_t x, uint32_t y) {
  if (!TPAT) return TCOL;
  return ((16 + 32 * x) & 255) | ((16 + 32 * y) & 255) << 8 | ((8 * x + 3 * y + 64) & 255) << 16 | 0xffu << 24;
}
// What the shader reads back for a texel (r8: R,0,0,1).
static uint32_t texel_read(uint32_t x, uint32_t y) { uint32_t t = texel(x, y); return TFMT == 2 ? (t & 0xff) | 0xff000000u : t; }

static uint32_t blendw(uint32_t s, uint32_t d) {
  uint32_t o = 0; float sa = (float)(s >> 24) / 255.0f;
  for (int i = 0; i < 4; i++) {
    float sc = (float)(s >> 8 * i & 255) / 255.0f, dc = (float)(d >> 8 * i & 255) / 255.0f, r;
    if (BLEND == 1) r = i < 3 ? sc * sa + dc * (1 - sa) : sc + dc * (1 - sa); else r = sc + dc;
    if (r > 1) r = 1;
    o |= (uint32_t)(r * 255.0f + 0.5f) << 8 * i;
  }
  return o;
}
static uint32_t maxdiff(uint32_t a, uint32_t b) {
  uint32_t m = 0; for (int i = 0; i < 4; i++) { int d = (int)(a >> 8 * i & 255) - (int)(b >> 8 * i & 255); if (d < 0) d = -d; if ((uint32_t)d > m) m = (uint32_t)d; }
  return m;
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
static VkMemoryPropertyFlags memflags(VkPhysicalDevice pd, int t) { VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp); return mp.memoryTypes[t].propertyFlags; }

static int mkbuf(VkPhysicalDevice pd, VkDevice d, VkDeviceSize size, VkBufferUsageFlags use, VkBuffer *b, VkDeviceMemory *m, void **p) {
  VkBufferCreateInfo bc = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = use}; CK(vkCreateBuffer(d, &bc, 0, b));
  VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, *b, &mr);
  int mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
  if (mt < 0) { printf("FAIL no host-visible memory\n"); return 1; }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
  CK(vkAllocateMemory(d, &ma, 0, m)); CK(vkBindBufferMemory(d, *b, *m, 0)); CK(vkMapMemory(d, *m, 0, VK_WHOLE_SIZE, 0, p));
  return 0;
}

int main(int argc, char **argv) {
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='); if (!e) { printf("usage: see the comment at the top of captri.c\n"); return 2; }
    *e++ = 0; uint32_t v = strtoul(e, 0, 0); const char *o = argv[i]; int nw = 1;
    if (!strcmp(o, "colour")) COLOUR = v, nw = 0; else if (!strcmp(o, "pos")) POS = v, nw = 0; else if (!strcmp(o, "size")) W = H = v, nw = 0;
    else if (!strcmp(o, "width")) W = v, nw = 0; else if (!strcmp(o, "height")) H = v, nw = 0;
    else if (!strcmp(o, "tiling")) { nw = 0; if (!strcmp(e, "linear")) LINEAR = 1; else if (!strcmp(e, "optimal")) LINEAR = 0; else { printf("bad tiling\n"); return 2; } }
    else if (!strcmp(o, "format")) { nw = 0; if (!strcmp(e, "bgra8")) BGRA = 1; else if (!strcmp(e, "rgba8")) BGRA = 0; else { printf("bad format\n"); return 2; } }
    else if (!strcmp(o, "storage")) STORAGE = v, nw = 0; else if (!strcmp(o, "mutable")) MUTABLE = v, nw = 0; else if (!strcmp(o, "host")) HOST = v, nw = 0;
    else if (!strcmp(o, "tris")) TRIS = v, nw = 0; else if (!strcmp(o, "vb")) VB = v, nw = 0; else if (!strcmp(o, "depth")) DEPTH = v, nw = 0;
    else if (!strcmp(o, "clear")) CLEARONLY = v, nw = 0; else if (!strcmp(o, "dir")) DIR = e, nw = 0;
    else if (!strcmp(o, "tex")) TEX = v; else if (!strcmp(o, "texw")) TW = v; else if (!strcmp(o, "texh")) TH = v;
    else if (!strcmp(o, "texfmt")) { if (!strcmp(e, "rgba8")) TFMT = 0; else if (!strcmp(e, "bgra8")) TFMT = 1; else if (!strcmp(e, "r8")) TFMT = 2; else { printf("bad texfmt\n"); return 2; } }
    else if (!strcmp(o, "textiling")) { if (!strcmp(e, "linear")) TLIN = 1; else if (!strcmp(e, "optimal")) TLIN = 0; else { printf("bad textiling\n"); return 2; } }
    else if (!strcmp(o, "texhost")) THOST = v; else if (!strcmp(o, "texmap")) TMAP = v;
    else if (!strcmp(o, "filter")) { if (!strcmp(e, "nearest")) TFILT = 0; else if (!strcmp(e, "linear")) TFILT = 1; else { printf("bad filter\n"); return 2; } }
    else if (!strcmp(o, "addr")) TADDR = v;
    else if (!strcmp(o, "pattern")) { if (!strcmp(e, "solid")) TPAT = 0; else if (!strcmp(e, "grad")) TPAT = 1; else { printf("bad pattern\n"); return 2; } }
    else if (!strcmp(o, "texcol")) TCOL = v; else if (!strcmp(o, "expect")) EXPECT = v, HAVE_EXPECT = 1;
    else if (!strcmp(o, "check")) { if (!strcmp(e, "tex")) CHECKTEX = 1; else { printf("bad check\n"); return 2; } }
    else if (!strcmp(o, "tol")) TOL = v; else if (!strcmp(o, "blend")) BLEND = v;
    else if (!strcmp(o, "scx")) SCX = v, HAVE_SC = 1; else if (!strcmp(o, "scy")) SCY = v, HAVE_SC = 1;
    else if (!strcmp(o, "scw")) SCW = v, HAVE_SC = 1; else if (!strcmp(o, "sch")) SCH = v, HAVE_SC = 1; else if (!strcmp(o, "dynsc")) DYNSC = v;
    else if (!strcmp(o, "draws")) DRAWS = v; else if (!strcmp(o, "pos2")) POS2 = v; else if (!strcmp(o, "colour2")) COLOUR2 = v;
    else if (!strcmp(o, "index")) INDEX = v; else if (!strcmp(o, "vcomp")) VCOMP = v; else if (!strcmp(o, "vstride")) VSTRIDE = v;
    else if (!strcmp(o, "voff")) VOFF = v; else if (!strcmp(o, "vloc")) VLOC = v; else if (!strcmp(o, "vattr2")) VATTR2 = v;
    else if (!strcmp(o, "vrate")) VRATE = v; else if (!strcmp(o, "pc3")) PC3 = v;
    else { printf("unknown option %s\n", argv[i]); return 2; }
    NEWOPT |= nw;
  }
  if (POS > 3 || W < 1 || W > 4096 || H < 1 || H > 4096 || TRIS < 1 || TRIS > 1000 || STORAGE > 1 || MUTABLE > 1 || HOST > 1) { printf("bad option value\n"); return 2; }
  if (HOST && !LINEAR) { printf("host=1 needs tiling=linear\n"); return 2; }
  if (!HAVE_SC) { SCW = W; SCH = H; } else { if (!SCW) SCW = W - SCX; if (!SCH) SCH = H - SCY; }
  if (!VSTRIDE) VSTRIDE = VATTR2 == 1 ? (VOFF + 16 > 4 * VCOMP ? VOFF + 16 : 4 * VCOMP) : VOFF + 4 * VCOMP;
  if (TEX > 1 || TW < 1 || TW > 4096 || TH < 1 || TH > 4096 || THOST > 1 || TMAP > 1 || TADDR > 3 || CHECKTEX > TEX || BLEND > 2 || DYNSC > 1 ||
      SCX + SCW > W || SCY + SCH > H || DRAWS < 1 || DRAWS > 2 || POS2 > 3 || (INDEX && INDEX != 16 && INDEX != 32) || VCOMP < 2 || VCOMP > 4 ||
      VSTRIDE < VOFF + 4 * VCOMP || VSTRIDE > 256 || VLOC > 14 || VATTR2 > 2 || VRATE > 1 || PC3 > 1) { printf("bad option value\n"); return 2; }
  if (THOST && !TLIN) { printf("texhost=1 needs textiling=linear\n"); return 2; }
  if ((VCOMP != 2 || VOFF || VLOC || VATTR2 || VRATE || VSTRIDE != 8) && !VB) { printf("vertex layout options need vb=1\n"); return 2; }
  if (VATTR2 == 1 && VSTRIDE < VOFF + 16) { printf("vattr2=1 needs vstride >= voff+16\n"); return 2; }
  if (VRATE && (TRIS != 1 || DRAWS != 1 || INDEX)) { printf("vrate=1 needs tris=1 draws=1 index=0\n"); return 2; }
  if (PC3 && (VB || TRIS != 1 || DRAWS != 1)) { printf("pc3=1 needs vb=0 tris=1 draws=1\n"); return 2; }
  if (CLEARONLY && NEWOPT) { printf("clear=1 takes no batch-4 option\n"); return 2; }
  // Expected words in memory: `colour` and the clear colour are R,G,B,A bytes; BGRA stores B,G,R,A.
  const uint32_t want_colour = BGRA ? swaprb(COLOUR) : COLOUR, want_clear = BGRA ? swaprb(CLEAR_WORD) : CLEAR_WORD;
  if (W == H) printf("CONFIG colour=0x%08x pos=%u size=%u tris=%u vb=%u depth=%u clear=%u", COLOUR, POS, W, TRIS, VB, DEPTH, CLEARONLY);
  else printf("CONFIG colour=0x%08x pos=%u width=%u height=%u tris=%u vb=%u depth=%u clear=%u", COLOUR, POS, W, H, TRIS, VB, DEPTH, CLEARONLY);
  if (LINEAR || BGRA || STORAGE || MUTABLE || HOST) printf(" tiling=%s format=%s storage=%u mutable=%u host=%u", LINEAR ? "linear" : "optimal", BGRA ? "bgra8" : "rgba8", STORAGE, MUTABLE, HOST);
  printf("\n");
  if (NEWOPT) {
    printf("CONFIG4 tex=%u texw=%u texh=%u texfmt=%u textiling=%u texhost=%u texmap=%u filter=%u addr=%u pattern=%u texcol=0x%08x", TEX, TW, TH, TFMT, TLIN, THOST, TMAP, TFILT, TADDR, TPAT, TCOL);
    printf(" expect=%s0x%08x check=%u tol=%u blend=%u scissor=%u,%u,%u,%u dynsc=%u draws=%u pos2=%u colour2=0x%08x index=%u", HAVE_EXPECT ? "" : "(none)", EXPECT, CHECKTEX, TOL, BLEND, SCX, SCY, SCW, SCH, DYNSC, DRAWS, POS2, COLOUR2, INDEX);
    printf(" vcomp=%u vstride=%u voff=%u vloc=%u vattr2=%u vrate=%u pc3=%u\n", VCOMP, VSTRIDE, VOFF, VLOC, VATTR2, VRATE, PC3);
  }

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

  // tex=1: the sampled image, sampler and descriptor set. Filled later by its own submit.
  VkFormat tf = TFMT == 2 ? VK_FORMAT_R8_UNORM : TFMT == 1 ? VK_FORMAT_B8G8R8A8_UNORM : VK_FORMAT_R8G8B8A8_UNORM;
  uint32_t tbpp = TFMT == 2 ? 1 : 4;
  VkImage timg = 0; VkDeviceMemory tmem = 0; VkImageView tview = 0; VkSampler tsamp = 0; VkDescriptorSetLayout dsl = 0; VkDescriptorSet dset = 0;
  VkBuffer tstage = 0; VkDeviceMemory tsmem = 0; void *tsp = 0;
  if (TEX) {
    VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(pd, tf, &fp);
    VkFormatFeatureFlags have = TLIN ? fp.linearTilingFeatures : fp.optimalTilingFeatures;
    VkFormatFeatureFlags need = VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT | (TFILT ? VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT : 0);
    printf("TEXFORMAT %d features 0x%x (needed 0x%x)\n", tf, have, need);
    if ((have & need) != need) { printf("FAIL texture format/tiling lacks features 0x%x\n", need & ~have); return 1; }
    VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = tf, .extent = {TW, TH, 1}, .mipLevels = 1,
      .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = TLIN ? VK_IMAGE_TILING_LINEAR : VK_IMAGE_TILING_OPTIMAL,
      .usage = VK_IMAGE_USAGE_SAMPLED_BIT | (THOST ? 0 : VK_IMAGE_USAGE_TRANSFER_DST_BIT),
      .initialLayout = THOST ? VK_IMAGE_LAYOUT_PREINITIALIZED : VK_IMAGE_LAYOUT_UNDEFINED};
    CK(vkCreateImage(d, &ii, 0, &timg)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, timg, &mr);
    int mt = THOST ? memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT)
                   : memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    if (mt < 0 && THOST) { printf("FAIL no host-visible memory type for the texture (bits 0x%x)\n", mr.memoryTypeBits); return 1; }
    if (mt < 0) mt = memtype(pd, mr.memoryTypeBits, 0);
    VkMemoryPropertyFlags mf = memflags(pd, mt);
    printf("TEXIMAGE size 0x%llx align 0x%llx memtypes 0x%x type %d flags 0x%x\n", (unsigned long long)mr.size, (unsigned long long)mr.alignment, mr.memoryTypeBits, mt, mf);
    VkDeviceSize toff = 0, tpitch = (VkDeviceSize)TW * tbpp;
    if (TLIN) {
      VkImageSubresource isr = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0}; VkSubresourceLayout sl; vkGetImageSubresourceLayout(d, timg, &isr, &sl);
      printf("TEXLAYOUT offset 0x%llx size 0x%llx rowPitch 0x%llx\n", (unsigned long long)sl.offset, (unsigned long long)sl.size, (unsigned long long)sl.rowPitch);
      toff = sl.offset; tpitch = sl.rowPitch;
    }
    VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
    CK(vkAllocateMemory(d, &ma, 0, &tmem)); CK(vkBindImageMemory(d, timg, tmem, 0));
    // Texel bytes in memory order for one texel.
    unsigned char *dst = 0;
    if (THOST || (TMAP && (mf & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT))) { void *p; CK(vkMapMemory(d, tmem, 0, VK_WHOLE_SIZE, 0, &p)); printf("TEXMAP mapped\n"); if (THOST) dst = p; }
    if (!THOST) { CK(mkbuf(pd, d, (VkDeviceSize)TW * TH * tbpp, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &tstage, &tsmem, &tsp)); dst = tsp; toff = 0; tpitch = (VkDeviceSize)TW * tbpp; }
    for (uint32_t y = 0; y < TH; y++) for (uint32_t x = 0; x < TW; x++) {
      uint32_t t = texel(x, y); unsigned char *p = dst + toff + y * tpitch + x * tbpp;
      if (TFMT == 2) p[0] = t & 255; else { if (TFMT == 1) t = swaprb(t); memcpy(p, &t, 4); }
    }
    VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = timg, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = tf,
      .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
    CK(vkCreateImageView(d, &vi, 0, &tview));
    VkFilter fl = TFILT ? VK_FILTER_LINEAR : VK_FILTER_NEAREST; VkSamplerAddressMode am = (VkSamplerAddressMode)TADDR;
    VkSamplerCreateInfo sci = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = fl, .minFilter = fl, .mipmapMode = VK_SAMPLER_MIPMAP_MODE_NEAREST,
      .addressModeU = am, .addressModeV = am, .addressModeW = am, .maxLod = 0, .borderColor = VK_BORDER_COLOR_FLOAT_OPAQUE_WHITE};
    CK(vkCreateSampler(d, &sci, 0, &tsamp));
    VkDescriptorSetLayoutBinding lb = {0, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0};
    VkDescriptorSetLayoutCreateInfo lci = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = 1, .pBindings = &lb};
    CK(vkCreateDescriptorSetLayout(d, &lci, 0, &dsl));
    VkDescriptorPoolSize ps = {VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1};
    VkDescriptorPoolCreateInfo pci = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = 1, .pPoolSizes = &ps};
    VkDescriptorPool dp; CK(vkCreateDescriptorPool(d, &pci, 0, &dp));
    VkDescriptorSetAllocateInfo dai = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = dp, .descriptorSetCount = 1, .pSetLayouts = &dsl};
    CK(vkAllocateDescriptorSets(d, &dai, &dset));
    VkDescriptorImageInfo dii = {tsamp, tview, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL};
    VkWriteDescriptorSet wds = {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = dset, .dstBinding = 0, .descriptorCount = 1,
      .descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, .pImageInfo = &dii};
    vkUpdateDescriptorSets(d, 1, &wds, 0, 0);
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
  const uint32_t vpc = PC3 ? 48 : 32; // vertex push bytes; the fragment colour follows
  VkPushConstantRange pcr[2] = {{VK_SHADER_STAGE_VERTEX_BIT, 0, vpc}, {VK_SHADER_STAGE_FRAGMENT_BIT, vpc, 16}};
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .pushConstantRangeCount = VB ? 1 : 2, .pPushConstantRanges = VB ? &pcr[1] : pcr};
  if (TEX) { plc.setLayoutCount = 1; plc.pSetLayouts = &dsl; }
  VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &plc, 0, &pl));
  uint32_t *vs, *fs; size_t vl, fl;
  if (load(VB ? "tri_vb.vert.spv" : "tri.vert.spv", &vs, &vl) || load("tri.frag.spv", &fs, &fl)) return 1;
  VkShaderModuleCreateInfo smc = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = vl, .pCode = vs}; VkShaderModule vm, fm;
  CK(vkCreateShaderModule(d, &smc, 0, &vm)); smc.codeSize = fl; smc.pCode = fs; CK(vkCreateShaderModule(d, &smc, 0, &fm));
  VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = vm, .pName = "main"},
    {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .module = fm, .pName = "main"}};
  const VkFormat vfmt[5] = {0, 0, VK_FORMAT_R32G32_SFLOAT, VK_FORMAT_R32G32B32_SFLOAT, VK_FORMAT_R32G32B32A32_SFLOAT};
  VkVertexInputBindingDescription vbd[2] = {{0, VSTRIDE, VRATE ? VK_VERTEX_INPUT_RATE_INSTANCE : VK_VERTEX_INPUT_RATE_VERTEX}, {1, 8, VK_VERTEX_INPUT_RATE_VERTEX}};
  VkVertexInputAttributeDescription vad[2] = {{VLOC, 0, vfmt[VCOMP], VOFF}, {VLOC + 1, VATTR2 == 2 ? 1 : 0, VK_FORMAT_R32G32_SFLOAT, VATTR2 == 2 ? 0 : VOFF + 8}};
  VkPipelineVertexInputStateCreateInfo vis = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO,
    .vertexBindingDescriptionCount = VB ? (VATTR2 == 2 ? 2 : 1) : 0, .pVertexBindingDescriptions = vbd,
    .vertexAttributeDescriptionCount = VB ? (VATTR2 ? 2 : 1) : 0, .pVertexAttributeDescriptions = vad};
  VkPipelineInputAssemblyStateCreateInfo ias = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST};
  VkViewport vp = {0, 0, (float)W, (float)H, 0, 1}; VkRect2D sc = {{0, 0}, {W, H}}, scis = {{(int32_t)SCX, (int32_t)SCY}, {SCW, SCH}};
  VkPipelineViewportStateCreateInfo vps = {VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO, .viewportCount = 1, .pViewports = &vp, .scissorCount = 1, .pScissors = HAVE_SC ? &scis : &sc};
  VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .polygonMode = VK_POLYGON_MODE_FILL,
    .cullMode = VK_CULL_MODE_NONE, .frontFace = VK_FRONT_FACE_COUNTER_CLOCKWISE, .lineWidth = 1};
  VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = VK_SAMPLE_COUNT_1_BIT};
  VkPipelineDepthStencilStateCreateInfo ds = {VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO, .depthTestEnable = VK_TRUE,
    .depthWriteEnable = VK_TRUE, .depthCompareOp = VK_COMPARE_OP_LESS};
  VkPipelineColorBlendAttachmentState cba = {.colorWriteMask = 0xf};
  VkPipelineColorBlendStateCreateInfo cbs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = 1, .pAttachments = &cba};
  VkDynamicState dyn = VK_DYNAMIC_STATE_SCISSOR;
  VkPipelineDynamicStateCreateInfo dys = {VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, .dynamicStateCount = 1, .pDynamicStates = &dyn};
  VkGraphicsPipelineCreateInfo gpc = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .stageCount = 2, .pStages = st, .pVertexInputState = &vis,
    .pInputAssemblyState = &ias, .pViewportState = &vps, .pRasterizationState = &rs, .pMultisampleState = &ms, .pDepthStencilState = DEPTH ? &ds : 0,
    .pColorBlendState = &cbs, .pDynamicState = DYNSC ? &dys : 0, .layout = pl, .renderPass = rp};
  // pi[0]: first draw (opaque when draws=2), pi[1]: the last draw (blend= applies). One pipeline unless draws=2 and blend.
  VkPipeline pi[2]; const int npipe = DRAWS == 2 && BLEND ? 2 : 1;
  for (int k = 0; k < npipe; k++) {
    int bl = k == npipe - 1 ? (int)BLEND : 0;
    cba = (VkPipelineColorBlendAttachmentState){.colorWriteMask = 0xf};
    if (bl == 1) cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_SRC_ALPHA, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, 0xf};
    if (bl == 2) cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE, VK_BLEND_OP_ADD, 0xf};
    CK(vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &pi[k]));
  }
  if (npipe == 1) pi[1] = pi[0];

  // Host-visible buffers: vertex positions (vb=1) and the readback.
  VkBuffer buf[2]; VkDeviceMemory bmem[2]; void *bp[2];
  const uint32_t nvert = TRIS * 3 * DRAWS;
  VkDeviceSize bsz[2] = {NEWOPT ? (VkDeviceSize)nvert * VSTRIDE : (VkDeviceSize)TRIS * 3 * 8, (VkDeviceSize)W * H * 4};
  VkBufferUsageFlags bu[2] = {VK_BUFFER_USAGE_VERTEX_BUFFER_BIT, VK_BUFFER_USAGE_TRANSFER_DST_BIT};
  for (int i = 0; i < 2; i++) if (mkbuf(pd, d, bsz[i], bu[i], &buf[i], &bmem[i], &bp[i])) return 1;
  if (!NEWOPT) { float *vtx = bp[0]; for (uint32_t t = 0; t < TRIS; t++) for (int k = 0; k < 3; k++) vertex(t, k, &vtx[(t * 3 + k) * 2], &vtx[(t * 3 + k) * 2 + 1]); }
  else {
    unsigned char *vb = bp[0]; memset(vb, 0, bsz[0]);
    for (uint32_t dr = 0; dr < DRAWS; dr++) for (uint32_t t = 0; t < TRIS; t++) for (int k = 0; k < 3; k++) {
      float f[4] = {0, 0, 0.5f, 1.0f}; vertexp(dr ? POS2 : POS, t, k, &f[0], &f[1]);
      memcpy(vb + ((dr * TRIS + t) * 3 + k) * VSTRIDE + VOFF, f, 4 * VCOMP);
    }
  }
  VkBuffer xbuf[2] = {0, 0}; VkDeviceMemory xmem[2]; void *xp[2];
  if (VATTR2 == 2) { if (mkbuf(pd, d, (VkDeviceSize)nvert * 8, VK_BUFFER_USAGE_VERTEX_BUFFER_BIT, &xbuf[0], &xmem[0], &xp[0])) return 1; memset(xp[0], 0, (size_t)nvert * 8); }
  if (INDEX) {
    if (mkbuf(pd, d, (VkDeviceSize)nvert * INDEX / 8, VK_BUFFER_USAGE_INDEX_BUFFER_BIT, &xbuf[1], &xmem[1], &xp[1])) return 1;
    for (uint32_t dr = 0; dr < DRAWS; dr++) for (uint32_t j = 0; j < 3 * TRIS; j++) { // each draw's vertex numbers, reversed
      uint32_t v = dr * 3 * TRIS + (3 * TRIS - 1 - j), at_ = dr * 3 * TRIS + j;
      if (INDEX == 16) ((uint16_t *)xp[1])[at_] = (uint16_t)v; else ((uint32_t *)xp[1])[at_] = v;
    }
  }
  uint32_t *px = bp[1]; for (uint32_t i = 0; i < W * H; i++) px[i] = 0xdeadbeef;
  struct { float v[6]; int32_t n; float pad; float c[4]; } pc, pc2;
  memcpy(pc.v, BASE[POS], sizeof pc.v); pc.n = (int32_t)TRIS; pc.pad = 0;
  for (int i = 0; i < 4; i++) pc.c[i] = (float)(COLOUR >> (8 * i) & 0xff) / 255.0f;
  pc2 = pc; memcpy(pc2.v, BASE[POS2], sizeof pc2.v);
  for (int i = 0; i < 4; i++) pc2.c[i] = (float)(COLOUR2 >> (8 * i) & 0xff) / 255.0f;
  float pc3v[12]; for (int k = 0; k < 3; k++) { vertex(0, k, &pc3v[4 * k], &pc3v[4 * k + 1]); pc3v[4 * k + 2] = 0.5f; pc3v[4 * k + 3] = 1.0f; }

  VkCommandPoolCreateInfo cpc = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cpc, 0, &cp));
  VkCommandBufferAllocateInfo cai = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 2};
  VkCommandBuffer cb[2]; CK(vkAllocateCommandBuffers(d, &cai, cb));
  VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};
  VkFenceCreateInfo fci = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe = 0; // created where the old code did, unless tex=1
  VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb[0]};

  // Submit 0 (tex=1 only): fill the texture and move it to SHADER_READ_ONLY. Its own submit, so the render stays alone.
  if (TEX) {
    CK(vkCreateFence(d, &fci, 0, &fe));
    VkCommandBuffer ub; VkCommandBufferAllocateInfo uai = cai; uai.commandBufferCount = 1; CK(vkAllocateCommandBuffers(d, &uai, &ub));
    vkBeginCommandBuffer(ub, &bg);
    VkImageMemoryBarrier tb = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = THOST ? VK_ACCESS_HOST_WRITE_BIT : 0,
      .dstAccessMask = THOST ? VK_ACCESS_SHADER_READ_BIT : VK_ACCESS_TRANSFER_WRITE_BIT,
      .oldLayout = THOST ? VK_IMAGE_LAYOUT_PREINITIALIZED : VK_IMAGE_LAYOUT_UNDEFINED,
      .newLayout = THOST ? VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL : VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
      .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = timg, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
    vkCmdPipelineBarrier(ub, THOST ? VK_PIPELINE_STAGE_HOST_BIT : VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,
      THOST ? VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT : VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, 0, 0, 0, 1, &tb);
    if (!THOST) {
      VkBufferImageCopy c = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {TW, TH, 1}};
      vkCmdCopyBufferToImage(ub, tstage, timg, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &c);
      tb.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT; tb.dstAccessMask = VK_ACCESS_SHADER_READ_BIT;
      tb.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL; tb.newLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
      vkCmdPipelineBarrier(ub, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, 0, 0, 0, 0, 0, 1, &tb);
    }
    CK(vkEndCommandBuffer(ub)); si.pCommandBuffers = &ub;
    printf("SUBMIT upload\n"); fflush(stdout);
    CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));
    si.pCommandBuffers = &cb[0];
  }

  // Submit 1: the render pass alone.
  VkClearValue cv[2]; cv[0].color.float32[0] = 0; cv[0].color.float32[1] = 0; cv[0].color.float32[2] = 0x40 / 255.0f; cv[0].color.float32[3] = 1;
  cv[1].depthStencil.depth = 1; cv[1].depthStencil.stencil = 0;
  VkRenderPassBeginInfo rbi = {VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, .renderPass = rp, .framebuffer = fb, .renderArea = sc, .clearValueCount = 1 + DEPTH, .pClearValues = cv};
  vkBeginCommandBuffer(cb[0], &bg); vkCmdBeginRenderPass(cb[0], &rbi, VK_SUBPASS_CONTENTS_INLINE);
  if (!CLEARONLY) {
    for (uint32_t dr = 0; dr < DRAWS; dr++) {
      if (dr == 0 || pi[1] != pi[0]) vkCmdBindPipeline(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pi[dr]);
      if (dr == 0 && DYNSC) vkCmdSetScissor(cb[0], 0, 1, &scis);
      if (dr == 0 && TEX) vkCmdBindDescriptorSets(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pl, 0, 1, &dset, 0, 0);
      void *pcd = dr ? (void *)&pc2 : (void *)&pc;
      if (PC3) vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_VERTEX_BIT, 0, 48, pc3v);
      else if (!VB) vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_VERTEX_BIT, 0, 32, pcd);
      vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_FRAGMENT_BIT, vpc, 16, dr ? pc2.c : pc.c);
      if (VB && dr == 0) {
        VkDeviceSize off[2] = {0, 0}; VkBuffer vbs[2] = {buf[0], xbuf[0]};
        vkCmdBindVertexBuffers(cb[0], 0, VATTR2 == 2 ? 2 : 1, vbs, off);
      }
      if (INDEX && dr == 0) vkCmdBindIndexBuffer(cb[0], xbuf[1], 0, INDEX == 16 ? VK_INDEX_TYPE_UINT16 : VK_INDEX_TYPE_UINT32);
      // vb=0: the vertex numbers restart at 0 for each draw (positions come from the push constants);
      // vb=1: draw 2 reads the second set of vertices
      uint32_t first = VB ? dr * 3 * TRIS : 0;
      if (INDEX) vkCmdDrawIndexed(cb[0], 3 * TRIS, 1, dr * 3 * TRIS, VB ? 0 : -(int32_t)(dr * 3 * TRIS), 0);
      else vkCmdDraw(cb[0], 3 * TRIS, 1, first, 0);
    }
  }
  vkCmdEndRenderPass(cb[0]); CK(vkEndCommandBuffer(cb[0]));
  if (!fe) CK(vkCreateFence(d, &fci, 0, &fe));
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
  uint32_t ok = 0, bad = 0, skip = 0, inside = 0, worst = 0;
  uint32_t hw[8] = {0}, hn[8] = {0}; // words seen in drawn pixels (batch-4 runs): the truth even when the check fails
  for (uint32_t y = 0; y < H; y++) {
    char row[65]; uint32_t rl = 0;
    for (uint32_t x = 0; x < W; x++) {
      uint32_t w = px[y * W + x], want;
      if (!NEWOPT) {
        int c = CLEARONLY ? 0 : covered(x + 0.5f, y + 0.5f);
        if (rl < 64) row[rl++] = w == want_colour ? '#' : w == want_clear ? '.' : '?';
        if (c < 0) { skip++; continue; }
        want = c ? want_colour : want_clear; inside += c;
        if (w == want) ok++; else if (bad++ < 8) printf("BAD x=%u y=%u got 0x%08x want 0x%08x\n", x, y, w, want);
        continue;
      }
      // batch 4: layered expectation (clear, then each draw in order), scissor, texture, blend, expect=
      int edge = 0, cov = 0; uint32_t e = CLEAR_WORD; // R,G,B,A word before the target's format swap
      int insc = x >= SCX && x < SCX + SCW && y >= SCY && y < SCY + SCH;
      for (uint32_t dr = 0; dr < DRAWS && insc && !VRATE; dr++) {
        int c = coveredp(dr ? POS2 : POS, x + 0.5f, y + 0.5f);
        if (c < 0) edge = 1;
        if (c != 1) continue;
        cov = 1; uint32_t s = dr ? COLOUR2 : COLOUR;
        if (CHECKTEX) s = texel_read((uint32_t)((x + 0.5f) * TW / W), (uint32_t)((y + 0.5f) * TH / H));
        if (dr == DRAWS - 1) e = HAVE_EXPECT ? EXPECT : BLEND ? blendw(s, e) : s; else e = s;
      }
      want = BGRA ? swaprb(e) : e;
      if (rl < 64) row[rl++] = w == want_clear ? '.' : w == want ? '#' : '?';
      if (edge) { skip++; continue; }
      inside += cov;
      if (cov) { int k = 0; while (k < 8 && hn[k] && hw[k] != w) k++; if (k < 8) { hw[k] = w; hn[k]++; } }
      uint32_t md = maxdiff(w, want); if (md > worst) worst = md;
      if (md <= TOL) ok++; else if (bad++ < 8) printf("BAD x=%u y=%u got 0x%08x want 0x%08x\n", x, y, w, want);
    }
    row[rl] = 0; if (W <= 64 && H <= 64) printf("ROW %3u %s\n", y, row);
  }
  if (NEWOPT) {
    printf("WORDS"); for (int k = 0; k < 8 && hn[k]; k++) printf(" 0x%08x:%u", hw[k], hn[k]);
    printf("\nMAXDIFF %u (tol %u)\n", worst, TOL);
  }
  printf("RESULT %s ok=%u bad=%u edge=%u covered=%u\n", bad ? "FAIL" : "PASS", ok, bad, skip, inside);
  return bad ? 1 : 0;
}
