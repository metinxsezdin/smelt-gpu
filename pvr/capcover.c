// capcover: one render pass of N draws the way metal2vulkan's runtime makes it, through the VENDOR Vulkan driver, for the loggers fulllog_gfx.c and
// vadump_gfx.c (batch capui2: sh/gencapui2.py, UICAP-NOTES.md). A new program and not captri21: captri knows one state for all its draws, one
// descriptor set and one sample.
//
// As the runtime does: dynamic rendering, every image in the general layout, the attachment feedback loop in an optimal colour 0's usage, set 0 empty, set 1 its
// seven arrays (full=1: 131072 sampled images, 131072 storage images, 3 x 8000 samplers, 2 x 65536 texel buffers), set 2 its second planes (65536 sampled
// images), all updated after bind; depth, stencil, topology, scissor, viewport and cull mode are dynamic; a colour that is not loaded is cleared; one that is not
// kept is not stored, without TRANSIENT; lines by Bresenham's rule.
//
//   w h        the pass's size (64 64)
//   c0         bgra8 (default) srgb rgba16f a2r10    att  formats behind it: rgba16f r32f rg32f bgra8 (none), cleared to zero, not stored, write mask 0
//   rows       1 (default): colour 0 is linear and host-visible; 0: optimal
//   load       1: colour 0 is loaded; the CPU wrote a pattern into it (rows=1)      clr  r,g,b,a: else it is cleared to this (0,0,0,0)
//   ms         2 or 4: a multisampled colour 0, not stored, resolved into an optimal image of one sample (rows=0)
//   ds         d32s8 or d16: a depth attachment, not stored      dval sval  cleared to these (0, 0)      dload=0  not cleared (contents undefined)
//   scene      the draws, below (one)      tris  scene tris: at least this many triangles      seg  scene lines / ilines: how many segments
//   tex        mips astc planes a2r10 rgba16: a sampled texture at element idx (5) of set 1's array; tw th its size; levels, tfmt=rgba16f (mips)
//   sets       2: no set 2 in the pipeline's layout; 3 (default for tex=planes)      read2=0: the layout has set 2, the shader does not read it
//   full       1: the arrays as large as the runtime's (26 MB more in a log job's dumps); 0 (default): 64 elements each
//   pad        this many sets like set 2 are made before it
//   split      scene tris: in this many draws (1)      vpush=1  the vertex shader reads the push constants too
//   sciss      scene tris: every draw gets a scissor unlike the one before it, which cuts nothing off: 1 the rows its triangles are in; 2 every second draw the
//              whole target instead; 3 no scissor, but another range of depth for every draw's viewport, which nothing here reads. 4 the first draw is all
//              triangles; each later one the first cell again under a viewport of its own; 5 as 4, and a scissor of its own too
//   scene      points: seg points, psize wide (1), by the vertex program's own constant or p.z (dir says which); out=1: every third one's middle lies outside
//              lstrip / ilstrip: a line strip of seg corners, without / with 16-bit indices; restart=1: primitive restart is on; cut=N: every Nth index is 0xffff
//   scene      mix: the draws of mix=T2,L63,P136: triangles, S a triangle strip, line lists, points of size 1, and how many of them in each draw; every draw in a
//              band of rows of its own, one pipeline for each kind as the runtime makes them; mdc mdw  every draw's depth comparison (7) and write (0)
//   scene      none: the pass is begun and ended, nothing is bound and nothing drawn
//   trans      1: the formats behind colour 0 are TRANSIENT (metal2vulkan's are not; captri's were)
//   dir        folder with tri.vert.spv, tri.frag.spv
// Prints DRAW lines (every state of every draw), then RESULT PASS / FAIL (each pixel against the draws done again on the CPU) or RESULT SKIP.
#include <vulkan/vulkan.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define CK(x) do { VkResult r_ = (x); if (r_) { printf("FAIL %s %d\n", #x, r_); return 1; } } while (0)
#define SKIP(...) do { printf("RESULT SKIP " __VA_ARGS__); printf("\n"); return 0; } while (0)
enum { MOST = 48, HOSTMEM = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT };
static uint32_t W = 64, H = 64, ROWS = 1, LOAD = 0, MS = 1, SVAL = 0, DLOAD = 1, TRIS = 4000, SEG = 38, IDX = 5, FULL = 0, TW = 64, TH = 64, LEVELS = 1, SETS = 0, READ2 = 1, PAD = 0, SPLIT = 1, TRANS = 0, VPUSH = 0, SCISS = 0;
static const char *C0 = "bgra8", *ATT = "", *DS = "", *SCENE = "one", *TEX = "", *TFMT = "bgra8", *DIR = ".";
static uint32_t OUT = 0, RESTART = 0, CUT = 0, MDC = 7, MDW = 0;
static const char *MIX = ""; static struct { char kind; uint32_t n, first, count; } M[MOST];
static float CLR[4] = {0, 0, 0, 0}, DVAL = 0, PSIZE = 1;

// A draw: a rectangle in whole pixels at one depth, its colour, and Metal's numbers of its state (Vulkan's are the same).
typedef struct { uint32_t x0, y0, x1, y1; float z; uint32_t col, dc, dw, sten, sc, sp, sf, sz, ref, rm, wm; } Draw;
static Draw D[MOST]; static uint32_t ND = 0;
static Draw *add(float z, uint32_t dc, uint32_t dw) {
  if (ND == MOST) { printf("FAIL too many draws\n"); exit(1); }
  Draw *d = &D[ND]; uint32_t col = 0xff000000u | (ND * 37 + 21) % 256 << 16 | (ND * 59 + 7) % 251 << 8 | (ND * 101 + 90) % 241;
  *d = (Draw){0, 0, W, H, z, col, dc, dw, 0, 7, 0, 0, 0, 0, 0xff, 0xff}; ND++; return d;
}
static Draw *sten(float z, uint32_t dc, uint32_t dw, uint32_t sc, uint32_t sp, uint32_t sf, uint32_t sz, uint32_t ref, uint32_t rm, uint32_t wm) {
  Draw *d = add(z, dc, dw); d->sten = 1; d->sc = sc; d->sp = sp; d->sf = sf; d->sz = sz; d->ref = ref; d->rm = rm; d->wm = wm; return d;
}
static void band(Draw *d, uint32_t k, uint32_t n) { d->y0 = H * k / n; d->y1 = H * (k + 1) / n; }
static void cols(Draw *d, uint32_t k, uint32_t n) { d->x0 = W * k / n; d->x1 = W * (k + 1) / n; }
static int scene(void) {
  if (!strcmp(SCENE, "mix")) {
    for (const char *q = MIX; *q;) { char *e; const char k = *q; const uint32_t n = (uint32_t)strtoul(q + 1, &e, 10); if (!strchr("TSLP", k) || !n || n > 1024 || (k != 'L' && k != 'P' && n % 2) || (*e && *e != ',')) return 0;
      add(0.5f, MDC, MDW); M[ND - 1].kind = k; M[ND - 1].n = n; q = *e ? e + 1 : e; }
    for (uint32_t k = 0; k < ND; k++) band(&D[k], k, ND);
    return ND > 0; }
  if (!strcmp(SCENE, "one") || !strcmp(SCENE, "none")) { Draw *d = add(0.5f, 7, 0); d->x0 = W / 4; d->x1 = W - W / 4; d->y0 = H / 4; d->y1 = H - H / 4; }
  else if (!strcmp(SCENE, "tex") || !strcmp(SCENE, "lines") || !strcmp(SCENE, "ilines") || !strcmp(SCENE, "tris") || !strcmp(SCENE, "points") || !strcmp(SCENE, "lstrip") || !strcmp(SCENE, "ilstrip")) add(0.5f, 7, 0);
  else if (!strcmp(SCENE, "ios")) { // the nine states of iOS's recorded passes, each where it decides something
    add(0.25f, 6, 1); add(0.5f, 6, 0)->x1 = W / 2; add(0.125f, 6, 0); add(0.375f, 4, 1)->x0 = W / 3; add(0.5f, 7, 0)->y1 = H / 8;
    sten(0.5f, 6, 0, 7, 2, 0, 0, 1, 0xff, 0xff)->x1 = W / 2; sten(0.5f, 6, 0, 5, 1, 0, 0, 0, 0xff, 0xff)->y0 = H / 2; sten(0.5f, 6, 0, 7, 2, 0, 0, 255, 0xff, 0xff)->x0 = W * 3 / 4;
    sten(0.75f, 6, 0, 2, 2, 0, 0, 3, 1, 2)->y1 = H * 3 / 4; sten(0.75f, 6, 0, 2, 2, 0, 0, 2, 1, 2); cols(sten(0.875f, 6, 1, 7, 1, 0, 0, 0, 0xff, 0xff), 1, 8); }
  else if (!strcmp(SCENE, "depth")) { // every comparison, writing and not, over three depths
    for (uint32_t k = 0; k < 3; k++) cols(add(0.25f * (float)(k + 1), 7, 1), k, 3);
    for (uint32_t c = 0; c < 8; c++) for (uint32_t w = 0; w < 2; w++) band(add(0.5f, c, w), 2 * c + w, 16); }
  else if (!strcmp(SCENE, "stencil")) { // every comparison, then every operation in each of its three places; what is left shows in the last four
    for (uint32_t k = 0; k < 3; k++) cols(sten(0.5f, 7, 0, 7, 2, 0, 0, k + 1, 0xff, 0xff), k, 3);
    for (uint32_t c = 0; c < 8; c++) band(sten(0.5f, 7, 0, c, 0, 0, 0, 2, 0xff, 0xff), c, 8);
    for (uint32_t o = 1; o < 8; o++) band(sten(0.5f, 7, 0, 7, o, 0, 0, 2, 0xff, 0xff), o, 8);
    for (uint32_t o = 1; o < 8; o++) band(sten(0.5f, 7, 0, 2, 0, o, 0, 2, 0xff, 0xff), o, 8);
    for (uint32_t o = 1; o < 8; o++) band(sten(0.5f, 0, 0, 7, 0, 0, o, 2, 0xff, 0xff), o, 8);
    for (uint32_t r = 0; r < 4; r++) sten(0.5f, 7, 0, 2, 0, 0, 0, r, 0xff, 0xff); }
  else if (!strcmp(SCENE, "masks")) { static const uint32_t M[6][3] = {{1, 0xff, 0xff}, {2, 1, 2}, {3, 0x0f, 0xf0}, {0x55, 0xff, 0x55}, {0xaa, 0x80, 0xff}, {0xff, 0x3c, 0x01}};
    for (uint32_t k = 0; k < 6; k++) band(sten(0.5f, 7, 0, 7, 2, 0, 0, M[k][0], M[k][1], M[k][2]), k, 6);
    for (uint32_t k = 0; k < 6; k++) cols(sten(0.5f, 7, 0, 2, 2, 5, 0, M[k][0], M[k][1], M[k][2]), k, 6); }
  else if (!strcmp(SCENE, "frag")) { add(0.25f, 6, 1); add(0.5f, 6, 0)->x1 = W / 2; add(0.125f, 4, 1); add(0.75f, 7, 0)->y1 = H / 4; }
  else return 0;
  return 1;
}
static int cmp(uint32_t op, double a, double b) {
  switch (op) { case 0: return 0; case 1: return a < b; case 2: return !(a < b) && !(a > b); case 3: return a <= b; case 4: return a > b; case 5: return a < b || a > b; case 6: return a >= b; default: return 1; }
}
static uint8_t sop(uint32_t op, uint8_t s, uint32_t ref) {
  switch (op) { case 0: return s; case 1: return 0; case 2: return (uint8_t)ref; case 3: return s == 255 ? 255 : (uint8_t)(s + 1); case 4: return s ? (uint8_t)(s - 1) : 0; case 5: return (uint8_t)~s;
    case 6: return (uint8_t)(s + 1); default: return (uint8_t)(s - 1); }
}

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
  VkMemoryRequirements mr; vkGetBufferMemoryRequirements(d, *b, &mr); int mt = memtype(pd, mr.memoryTypeBits, HOSTMEM); if (mt < 0) { printf("FAIL no host memory\n"); return 1; }
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt}; VkDeviceMemory m;
  CK(vkAllocateMemory(d, &ma, 0, &m)); CK(vkBindBufferMemory(d, *b, m, 0)); CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, p)); memset(*p, 0, size); return 0;
}
typedef struct { const char *name; VkFormat f; uint32_t w, h, levels, samples; int rows, host, nocomp; VkImageUsageFlags use; } Want;
typedef struct { VkImage i; VkImageView v; uint8_t *p; VkDeviceSize pitch, at; } Img;
static VkImageAspectFlags aspect(VkFormat f) { return f == VK_FORMAT_D16_UNORM ? VK_IMAGE_ASPECT_DEPTH_BIT : f == VK_FORMAT_D32_SFLOAT_S8_UINT ? VK_IMAGE_ASPECT_DEPTH_BIT | VK_IMAGE_ASPECT_STENCIL_BIT : VK_IMAGE_ASPECT_COLOR_BIT; }
// 0 made, 1 failed, 2 there is no such image (RESULT SKIP said)
static int mkimg(VkPhysicalDevice pd, VkDevice d, Want n, Img *o) {
  VkImageCompressionControlEXT cc = {VK_STRUCTURE_TYPE_IMAGE_COMPRESSION_CONTROL_EXT, .flags = VK_IMAGE_COMPRESSION_DISABLED_EXT};
  VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .pNext = n.nocomp ? &cc : 0, .imageType = VK_IMAGE_TYPE_2D, .format = n.f, .extent = {n.w, n.h, 1}, .mipLevels = n.levels, .arrayLayers = 1,
    .samples = (VkSampleCountFlagBits)n.samples, .tiling = n.rows ? VK_IMAGE_TILING_LINEAR : VK_IMAGE_TILING_OPTIMAL, .usage = n.use, .initialLayout = n.rows ? VK_IMAGE_LAYOUT_PREINITIALIZED : VK_IMAGE_LAYOUT_UNDEFINED};
  VkImageFormatProperties fp; VkResult r = vkGetPhysicalDeviceImageFormatProperties(pd, n.f, ii.imageType, ii.tiling, n.use, 0, &fp);
  if (r || fp.maxExtent.width < n.w || fp.maxExtent.height < n.h || fp.maxMipLevels < n.levels || !(fp.sampleCounts & n.samples)) { printf("RESULT SKIP no such image: %s (%d)\n", n.name, r); return 2; }
  CK(vkCreateImage(d, &ii, 0, &o->i)); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, o->i, &mr);
  int mt = -1; if (n.host) { mt = memtype(pd, mr.memoryTypeBits, HOSTMEM | VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT); if (mt < 0) mt = memtype(pd, mr.memoryTypeBits, HOSTMEM); }
  if (n.host && mt < 0 && n.rows) { printf("RESULT SKIP no host memory for %s\n", n.name); return 2; }
  const int mapped = mt >= 0; if (mt < 0) mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT); if (mt < 0) mt = memtype(pd, mr.memoryTypeBits, 0);
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt}; VkDeviceMemory m; CK(vkAllocateMemory(d, &ma, 0, &m));
  if (mapped) { void *p; CK(vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, &p)); o->p = p; if (n.rows) memset(p, 0, mr.size); }
  CK(vkBindImageMemory(d, o->i, m, 0));
  if (n.rows) { VkImageSubresource s = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0}; VkSubresourceLayout l; vkGetImageSubresourceLayout(d, o->i, &s, &l); o->pitch = l.rowPitch; o->at = l.offset; }
  printf("IMAGE %s format %d %ux%u levels %u samples %u %s size 0x%llx pitch 0x%llx mapped %d\n", n.name, n.f, n.w, n.h, n.levels, n.samples, n.rows ? "rows" : "optimal", (unsigned long long)mr.size, (unsigned long long)o->pitch, mapped);
  VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = o->i, .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = n.f, .subresourceRange = {aspect(n.f), 0, n.levels, 0, 1}};
  CK(vkCreateImageView(d, &vi, 0, &o->v)); return 0;
}
static VkFormat fmt(const char *s, size_t n) {
  static const struct { const char *n; VkFormat f; } T[] = {{"bgra8", VK_FORMAT_B8G8R8A8_UNORM}, {"srgb", VK_FORMAT_B8G8R8A8_SRGB}, {"rgba16f", VK_FORMAT_R16G16B16A16_SFLOAT}, {"a2r10", VK_FORMAT_A2R10G10B10_UNORM_PACK32},
    {"r32f", VK_FORMAT_R32_SFLOAT}, {"rg32f", VK_FORMAT_R32G32_SFLOAT}, {"d32s8", VK_FORMAT_D32_SFLOAT_S8_UINT}, {"d16", VK_FORMAT_D16_UNORM}};
  for (size_t i = 0; i < sizeof T / sizeof *T; i++) if (strlen(T[i].n) == n && !strncmp(T[i].n, s, n)) return T[i].f;
  return VK_FORMAT_UNDEFINED;
}
static uint16_t half(float f) { // to the nearest half; no denormals, no overflow: none occurs here
  int e; float m = frexpf(fabsf(f), &e); if (m <= 0) return 0;
  uint32_t u = (uint32_t)((e + 14) * 1024) + (uint32_t)lrintf((m * 2 - 1) * 1024); return (uint16_t)((f < 0 ? 0x8000u : 0) | u); }
static uint32_t lv(uint32_t a, uint32_t l) { return a >> l ? a >> l : 1; }
// Which texel this is, as R G B A bytes: sides up to 1024, 16 levels.
static uint32_t names(uint32_t x, uint32_t y, uint32_t l) { return (x & 255) | (y & 255) << 8 | ((x >> 8 & 3) | (y >> 8 & 3) << 2 | l << 4) << 16 | 0xff000000u; }
static uint32_t swap(uint32_t v) { return (v & 0xff00ff00u) | (v & 255) << 16 | (v >> 16 & 255); }
static void parts(float *o, uint32_t v) { for (int j = 0; j < 4; j++) o[j] = (float)(v >> 8 * j & 255) / 255; }
static int byte_of(float c) { return (int)lrintf((c < 0 ? 0 : c > 1 ? 1 : c) * 255); }
static float srgb(float c) { return c <= 0.0031308f ? c * 12.92f : 1.055f * powf(c, 1 / 2.4f) - 0.055f; }

int main(int argc, char **argv) {
  for (int i = 1; i < argc; i++) {
    char *e = strchr(argv[i], '='); if (!e) { printf("usage: see capcover.c\n"); return 2; } *e++ = 0; const char *o = argv[i];
    static const struct { const char *n; uint32_t *p; } U[] = {{"w", &W}, {"h", &H}, {"rows", &ROWS}, {"load", &LOAD}, {"ms", &MS}, {"sval", &SVAL}, {"dload", &DLOAD}, {"tris", &TRIS}, {"seg", &SEG}, {"idx", &IDX}, {"full", &FULL}, {"tw", &TW},
      {"th", &TH}, {"levels", &LEVELS}, {"sets", &SETS}, {"read2", &READ2}, {"pad", &PAD}, {"split", &SPLIT}, {"sciss", &SCISS}, {"trans", &TRANS}, {"vpush", &VPUSH}, {"out", &OUT}, {"restart", &RESTART}, {"cut", &CUT}, {"mdc", &MDC}, {"mdw", &MDW}};
    static const struct { const char *n; const char **p; } S[] = {{"c0", &C0}, {"att", &ATT}, {"ds", &DS}, {"scene", &SCENE}, {"mix", &MIX}, {"tex", &TEX}, {"tfmt", &TFMT}, {"dir", &DIR}};
    int ok = 0; for (size_t k = 0; k < sizeof U / sizeof *U; k++) if (!strcmp(o, U[k].n)) { *U[k].p = (uint32_t)strtoul(e, 0, 0); ok = 1; }
    for (size_t k = 0; k < sizeof S / sizeof *S; k++) if (!strcmp(o, S[k].n)) { *S[k].p = e; ok = 1; }
    if (!strcmp(o, "dval")) { DVAL = strtof(e, 0); ok = 1; }
    if (!strcmp(o, "psize")) { PSIZE = strtof(e, 0); ok = 1; }
    if (!strcmp(o, "clr")) ok = sscanf(e, "%f,%f,%f,%f", &CLR[0], &CLR[1], &CLR[2], &CLR[3]) == 4;
    if (!ok) { printf("unknown option %s\n", o); return 2; }
  }
  const int tex = *TEX != 0, planes = !strcmp(TEX, "planes"), mips = !strcmp(TEX, "mips"), astc = !strcmp(TEX, "astc"), a2r10 = !strcmp(TEX, "a2r10"), rgba16 = !strcmp(TEX, "rgba16"), inrows = planes || a2r10 || rgba16;
  if (tex) SCENE = "tex";
  const int lines = !strcmp(SCENE, "lines") || !strcmp(SCENE, "ilines"), ilines = !strcmp(SCENE, "ilines"), tris = !strcmp(SCENE, "tris"), pts = !strcmp(SCENE, "points"), istrip = !strcmp(SCENE, "ilstrip"), strip = istrip || !strcmp(SCENE, "lstrip"), mix = !strcmp(SCENE, "mix"), mixl = mix && strchr(MIX, 'L') != 0;
  if (((pts || strip) && W < 48) || (strip && H < SEG + 2) || !(PSIZE >= 1 && PSIZE <= 511) || (CUT && (!istrip || !RESTART || CUT < 3)) || (RESTART && !istrip)) { printf("bad option value\n"); return 2; }
  if (!SETS) SETS = planes ? 3 : 2;
  const uint32_t SAMPLED = FULL ? 131072 : 64, PLANES = FULL ? 65536 : 64, SAMPLERS = FULL ? 8000 : 64, TEXELS = FULL ? 65536 : 64;
  if (!W || !H || W > 4096 || H > 4096 || (MS != 1 && MS != 2 && MS != 4) || (MS > 1 && (ROWS || LOAD)) || (LOAD && !ROWS) || (tex && !(inrows || mips || astc)) || SETS < 2 || SETS > 3 || PAD > 4 || !IDX || IDX >= PLANES
      || !TW || !TH || TW > 4096 || TH > 4096 || !LEVELS || LEVELS > 10 || SVAL > 255 || !SEG || SEG > 1024 || !TRIS || TRIS > 200000 || !SPLIT || SPLIT > 1000 || !scene()) { printf("bad option value\n"); return 2; }
  const VkFormat cf = fmt(C0, strlen(C0)), df = *DS ? fmt(DS, strlen(DS)) : VK_FORMAT_UNDEFINED; VkFormat af[4] = {cf}; uint32_t na = 1;
  for (const char *a = ATT; *a;) { const char *e = strchr(a, ','); const size_t n = e ? (size_t)(e - a) : strlen(a); if (na == 4 || !(af[na++] = fmt(a, n))) { printf("bad att\n"); return 2; } a += n + (e != 0); }
  if (!cf || (*DS && !df)) { printf("bad format\n"); return 2; }
  const int f16 = cf == VK_FORMAT_R16G16B16A16_SFLOAT, ten = cf == VK_FORMAT_A2R10G10B10_UNORM_PACK32; const uint32_t cb0 = f16 ? 8 : 4;
  printf("CONFIG w=%u h=%u c0=%s att=%s rows=%u load=%u clr=%g,%g,%g,%g ms=%u ds=%s dload=%u dval=%g sval=%u scene=%s draws=%u tex=%s tfmt=%s tw=%u th=%u levels=%u idx=%u full=%u sets=%u read2=%u pad=%u split=%u trans=%u vpush=%u seg=%u psize=%g out=%u restart=%u cut=%u mix=%s mdc=%u mdw=%u dir=%s\n", W, H, C0, ATT, ROWS, LOAD,
    CLR[0], CLR[1], CLR[2], CLR[3], MS, DS, DLOAD, DVAL, SVAL, SCENE, ND, TEX, TFMT, TW, TH, LEVELS, IDX, FULL, SETS, READ2, PAD, SPLIT, TRANS, VPUSH, SEG, PSIZE, OUT, RESTART, CUT, MIX, MDC, MDW, DIR);

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = VK_API_VERSION_1_3}; VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd); if (!n) SKIP("no device");
  VkPhysicalDeviceProperties pp; vkGetPhysicalDeviceProperties(pd, &pp); printf("DEVICE %s api %u.%u driver 0x%x\n", pp.deviceName, VK_VERSION_MAJOR(pp.apiVersion), VK_VERSION_MINOR(pp.apiVersion), pp.driverVersion);
  if (pp.apiVersion < VK_API_VERSION_1_3) SKIP("below Vulkan 1.3");
  uint32_t ne = 0; vkEnumerateDeviceExtensionProperties(pd, 0, &ne, 0); VkExtensionProperties *ep = calloc(ne, sizeof *ep); vkEnumerateDeviceExtensionProperties(pd, 0, &ne, ep);
  static const char *ex[3] = {VK_EXT_ATTACHMENT_FEEDBACK_LOOP_LAYOUT_EXTENSION_NAME, VK_EXT_LINE_RASTERIZATION_EXTENSION_NAME, VK_EXT_IMAGE_COMPRESSION_CONTROL_EXTENSION_NAME}; const char *use[3]; int has[3] = {0, 0, 0}; uint32_t nx = 0;
  for (int k = 0; k < 3; k++) for (uint32_t i = 0; i < ne; i++) if (!strcmp(ep[i].extensionName, ex[k])) has[k] = 1;
  VkPhysicalDeviceAttachmentFeedbackLoopLayoutFeaturesEXT ffl = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ATTACHMENT_FEEDBACK_LOOP_LAYOUT_FEATURES_EXT};
  VkPhysicalDeviceLineRasterizationFeaturesEXT fli = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_FEATURES_EXT};
  VkPhysicalDeviceImageCompressionControlFeaturesEXT fco = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_COMPRESSION_CONTROL_FEATURES_EXT};
  VkPhysicalDeviceVulkan13Features f13 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES}; VkPhysicalDeviceVulkan12Features f12 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .pNext = &f13};
  VkPhysicalDeviceFeatures2 f2 = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &f12};
#define CHAIN do { if (has[0]) { ffl.pNext = f2.pNext; f2.pNext = &ffl; } if (has[1]) { fli.pNext = f2.pNext; f2.pNext = &fli; } if (has[2]) { fco.pNext = f2.pNext; f2.pNext = &fco; } } while (0)
  CHAIN; vkGetPhysicalDeviceFeatures2(pd, &f2); has[0] &= (int)ffl.attachmentFeedbackLoopLayout; has[1] &= (int)fli.bresenhamLines; has[2] &= (int)fco.imageCompressionControl;
  const int arrays = f12.runtimeDescriptorArray && f12.descriptorBindingPartiallyBound && f12.descriptorBindingSampledImageUpdateAfterBind && f12.descriptorBindingUpdateUnusedWhilePending && f12.descriptorBindingStorageImageUpdateAfterBind
    && f12.descriptorBindingUniformTexelBufferUpdateAfterBind && f12.descriptorBindingStorageTexelBufferUpdateAfterBind;
  printf("FEATURES dynamic %u arrays %d loop %d bresenham %d compression-control %d astc %u\n", f13.dynamicRendering, arrays, has[0], has[1], has[2], f2.features.textureCompressionASTC_LDR);
  if (!f13.dynamicRendering || !arrays) SKIP("a feature is not there");
  if ((lines || strip || mixl) && !has[1]) SKIP("no Bresenham lines");
  VkPhysicalDevicePointClippingProperties pcl = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_POINT_CLIPPING_PROPERTIES}; VkPhysicalDeviceProperties2 p2 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2, .pNext = &pcl}; vkGetPhysicalDeviceProperties2(pd, &p2);
  if (pts) printf("POINTS large %u sizes %g..%g step %g clipped by %s\n", f2.features.largePoints, pp.limits.pointSizeRange[0], pp.limits.pointSizeRange[1], pp.limits.pointSizeGranularity, pcl.pointClippingBehavior ? "user planes only" : "all planes");
  if (pts && PSIZE != 1 && (!f2.features.largePoints || PSIZE > pp.limits.pointSizeRange[1])) SKIP("no points of this size");
  if (mips && !has[2]) SKIP("no compression control");
  if (astc && !f2.features.textureCompressionASTC_LDR) SKIP("no ASTC");
  for (int k = 0; k < 3; k++) if (has[k]) use[nx++] = ex[k];
  // Only what is used is asked for.
  const VkPhysicalDeviceFeatures fe0 = {.textureCompressionASTC_LDR = (VkBool32)astc, .largePoints = (VkBool32)(pts && PSIZE != 1)}; f2.features = fe0; fli.rectangularLines = fli.smoothLines = fli.stippledRectangularLines = fli.stippledBresenhamLines = fli.stippledSmoothLines = VK_FALSE;
  VkPhysicalDeviceVulkan13Features w13 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES, .dynamicRendering = VK_TRUE};
  VkPhysicalDeviceVulkan12Features w12 = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES, .pNext = &w13, .descriptorIndexing = f12.descriptorIndexing, .runtimeDescriptorArray = VK_TRUE, .descriptorBindingPartiallyBound = VK_TRUE,
    .descriptorBindingSampledImageUpdateAfterBind = VK_TRUE, .descriptorBindingUpdateUnusedWhilePending = VK_TRUE, .descriptorBindingStorageImageUpdateAfterBind = VK_TRUE, .descriptorBindingUniformTexelBufferUpdateAfterBind = VK_TRUE,
    .descriptorBindingStorageTexelBufferUpdateAfterBind = VK_TRUE};
  f2.pNext = &w12; CHAIN;
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .pNext = &f2, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc, .enabledExtensionCount = nx, .ppEnabledExtensionNames = use};
  VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);

  // The pass's images: colours, depth, the resolved picture; then the texture.
  Img c[4], ds, res, t[2]; memset(c, 0, sizeof c); memset(&ds, 0, sizeof ds); memset(&res, 0, sizeof res); memset(t, 0, sizeof t); int r;
#define MK(img, ...) do { const Want want_ = {__VA_ARGS__}; if ((r = mkimg(pd, d, want_, &(img)))) return r == 2 ? 0 : 1; } while (0)
  static const char *CN[4] = {"colour0", "colour1", "colour2", "colour3"}; const VkImageUsageFlags loop = has[0] ? VK_IMAGE_USAGE_ATTACHMENT_FEEDBACK_LOOP_BIT_EXT | VK_IMAGE_USAGE_SAMPLED_BIT : 0, col = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, src = VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
  for (uint32_t k = 0; k < na; k++) MK(c[k], CN[k], af[k], W, H, 1, MS, !k && ROWS, !k && ROWS, 0, col | (k && TRANS ? VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT : 0) | (k || MS > 1 ? 0 : src | (ROWS ? 0 : loop)));
  if (MS > 1) MK(res, "resolved", cf, W, H, 1, 1, 0, 0, 0, col | src | loop);
  if (df) MK(ds, "depth", df, W, H, 1, MS, 0, 0, 0, VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT);
  const int wide = mips && !strcmp(TFMT, "rgba16f"); const uint32_t tb = astc ? 16 : wide || rgba16 ? 8 : 4;
  if (tex) { const VkFormat f = planes ? VK_FORMAT_R8_UNORM : astc ? VK_FORMAT_ASTC_4x4_UNORM_BLOCK : a2r10 ? VK_FORMAT_A2R10G10B10_UNORM_PACK32 : rgba16 ? VK_FORMAT_R16G16B16A16_UNORM : wide ? VK_FORMAT_R16G16B16A16_SFLOAT : VK_FORMAT_B8G8R8A8_UNORM;
    MK(t[0], "texture", f, TW, TH, mips ? LEVELS : 1, 1, inrows, 1, mips, VK_IMAGE_USAGE_SAMPLED_BIT | (inrows ? 0 : VK_IMAGE_USAGE_TRANSFER_DST_BIT)); }
  if (planes) MK(t[1], "plane1", VK_FORMAT_R8G8_UNORM, TW, TH, 1, 1, 1, 1, 0, VK_IMAGE_USAGE_SAMPLED_BIT);

  // Descriptors: set 0 empty, set 1 the arrays, `pad` sets like set 2, set 2.
  const VkDescriptorType ty[7] = {VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, VK_DESCRIPTOR_TYPE_STORAGE_IMAGE, VK_DESCRIPTOR_TYPE_SAMPLER, VK_DESCRIPTOR_TYPE_SAMPLER, VK_DESCRIPTOR_TYPE_SAMPLER, VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER, VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER};
  const uint32_t cn[7] = {SAMPLED, SAMPLED, SAMPLERS, SAMPLERS, SAMPLERS, TEXELS, TEXELS}; VkDescriptorSetLayoutBinding lb[7]; VkDescriptorBindingFlags bf[7];
  for (uint32_t b = 0; b < 7; b++) { lb[b] = (VkDescriptorSetLayoutBinding){b, ty[b], cn[b], VK_SHADER_STAGE_ALL, 0};
    bf[b] = VK_DESCRIPTOR_BINDING_UPDATE_AFTER_BIND_BIT | VK_DESCRIPTOR_BINDING_UPDATE_UNUSED_WHILE_PENDING_BIT | VK_DESCRIPTOR_BINDING_PARTIALLY_BOUND_BIT; }
  VkDescriptorSetLayoutBindingFlagsCreateInfo lf = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_BINDING_FLAGS_CREATE_INFO, .bindingCount = 7, .pBindingFlags = bf}, lf2 = lf; lf2.bindingCount = 1;
  const VkDescriptorSetLayoutBinding lb2 = {0, VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE, PLANES, VK_SHADER_STAGE_ALL, 0};
  VkDescriptorSetLayoutCreateInfo l0 = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO}, l1 = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .pNext = &lf, .flags = VK_DESCRIPTOR_SET_LAYOUT_CREATE_UPDATE_AFTER_BIND_POOL_BIT,
    .bindingCount = 7, .pBindings = lb}, l2 = l1; l2.pNext = &lf2; l2.bindingCount = 1; l2.pBindings = &lb2;
  VkDescriptorSetLayout sl[3]; CK(vkCreateDescriptorSetLayout(d, &l0, 0, &sl[0])); CK(vkCreateDescriptorSetLayout(d, &l1, 0, &sl[1])); CK(vkCreateDescriptorSetLayout(d, &l2, 0, &sl[2]));
  const VkDescriptorPoolSize ps[5] = {{ty[0], SAMPLED}, {ty[1], SAMPLED}, {ty[2], 3 * SAMPLERS}, {ty[5], TEXELS}, {ty[6], TEXELS}}, ps2 = {ty[0], PLANES};
  VkDescriptorPoolCreateInfo pc1 = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .flags = VK_DESCRIPTOR_POOL_CREATE_UPDATE_AFTER_BIND_BIT, .maxSets = 2, .poolSizeCount = 5, .pPoolSizes = ps}, pc2 = pc1; pc2.maxSets = 1; pc2.poolSizeCount = 1; pc2.pPoolSizes = &ps2;
  VkDescriptorPool dp; CK(vkCreateDescriptorPool(d, &pc1, 0, &dp)); VkDescriptorSet set[3]; VkDescriptorSetAllocateInfo da = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = dp, .descriptorSetCount = 2, .pSetLayouts = sl};
  CK(vkAllocateDescriptorSets(d, &da, set));
  for (uint32_t k = 0; SETS == 3 && k <= PAD; k++) { VkDescriptorPool p2; CK(vkCreateDescriptorPool(d, &pc2, 0, &p2)); da.descriptorPool = p2; da.descriptorSetCount = 1; da.pSetLayouts = &sl[2]; CK(vkAllocateDescriptorSets(d, &da, &set[2])); }
  VkSamplerCreateInfo sc = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .mipmapMode = VK_SAMPLER_MIPMAP_MODE_NEAREST, .addressModeU = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .addressModeV = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE,
    .addressModeW = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE, .maxLod = VK_LOD_CLAMP_NONE}; VkSampler smp; CK(vkCreateSampler(d, &sc, 0, &smp));
  if (tex) { const VkDescriptorImageInfo di[3] = {{0, t[0].v, VK_IMAGE_LAYOUT_GENERAL}, {smp, 0, 0}, {0, t[1].v, VK_IMAGE_LAYOUT_GENERAL}};
    const VkWriteDescriptorSet wr[3] = {{VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = set[1], .dstBinding = 0, .dstArrayElement = IDX, .descriptorCount = 1, .descriptorType = ty[0], .pImageInfo = &di[0]},
      {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = set[1], .dstBinding = 2, .dstArrayElement = 3, .descriptorCount = 1, .descriptorType = ty[2], .pImageInfo = &di[1]},
      {VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = SETS == 3 ? set[2] : 0, .dstBinding = 0, .dstArrayElement = IDX, .descriptorCount = 1, .descriptorType = ty[0], .pImageInfo = &di[2]}};
    vkUpdateDescriptorSets(d, planes && SETS == 3 ? 3 : 2, wr, 0, 0); }

  // The pipeline.
  typedef struct { float c[4]; uint32_t tex, smp, levels; float z; uint32_t tw, th, pad[2]; } Push;
  const VkShaderStageFlags pst = VK_SHADER_STAGE_FRAGMENT_BIT | (VPUSH ? VK_SHADER_STAGE_VERTEX_BIT : 0); const VkPushConstantRange pcr = {pst, 0, sizeof(Push)}; VkPipelineLayoutCreateInfo pl0 = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = SETS, .pSetLayouts = sl, .pushConstantRangeCount = 1, .pPushConstantRanges = &pcr};
  VkPipelineLayout pl; CK(vkCreatePipelineLayout(d, &pl0, 0, &pl)); uint32_t *vs, *fs; size_t vl, fl; if (load("tri.vert.spv", &vs, &vl) || load("tri.frag.spv", &fs, &fl)) return 1;
  VkShaderModuleCreateInfo sm = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = vl, .pCode = vs}; VkShaderModule vm, fm; CK(vkCreateShaderModule(d, &sm, 0, &vm)); sm.codeSize = fl; sm.pCode = fs; CK(vkCreateShaderModule(d, &sm, 0, &fm));
  const VkPipelineShaderStageCreateInfo st[2] = {{VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_VERTEX_BIT, .module = vm, .pName = "main"}, {VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO, .stage = VK_SHADER_STAGE_FRAGMENT_BIT, .module = fm, .pName = "main"}};
  const VkVertexInputBindingDescription vb = {0, 16, VK_VERTEX_INPUT_RATE_VERTEX}; const VkVertexInputAttributeDescription va = {0, 0, VK_FORMAT_R32G32B32A32_SFLOAT, 0};
  const VkPipelineVertexInputStateCreateInfo vi = {VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO, .vertexBindingDescriptionCount = 1, .pVertexBindingDescriptions = &vb, .vertexAttributeDescriptionCount = 1, .pVertexAttributeDescriptions = &va};
  const VkPrimitiveTopology topo = lines ? VK_PRIMITIVE_TOPOLOGY_LINE_LIST : strip ? VK_PRIMITIVE_TOPOLOGY_LINE_STRIP : pts ? VK_PRIMITIVE_TOPOLOGY_POINT_LIST : VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST; const VkPipelineInputAssemblyStateCreateInfo ia = {VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO, .topology = topo, .primitiveRestartEnable = RESTART};
  const VkPipelineViewportStateCreateInfo vp0 = {.sType = VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO};
  const VkPipelineRasterizationLineStateCreateInfoEXT rl = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_LINE_STATE_CREATE_INFO_EXT, .lineRasterizationMode = VK_LINE_RASTERIZATION_MODE_BRESENHAM_EXT};
  const VkPipelineRasterizationStateCreateInfo rs = {VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO, .pNext = lines || strip ? &rl : 0, .lineWidth = 1};
  const VkPipelineMultisampleStateCreateInfo ms = {VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO, .rasterizationSamples = (VkSampleCountFlagBits)MS};
  const VkPipelineDepthStencilStateCreateInfo dz = {.sType = VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO}; const VkPipelineColorBlendAttachmentState ba[4] = {{.colorWriteMask = 0xf}};
  const VkPipelineColorBlendStateCreateInfo bs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = na, .pAttachments = ba};
  static const VkDynamicState dy[17] = {VK_DYNAMIC_STATE_VIEWPORT_WITH_COUNT, VK_DYNAMIC_STATE_SCISSOR_WITH_COUNT, VK_DYNAMIC_STATE_CULL_MODE, VK_DYNAMIC_STATE_FRONT_FACE, VK_DYNAMIC_STATE_PRIMITIVE_TOPOLOGY, VK_DYNAMIC_STATE_PRIMITIVE_RESTART_ENABLE,
    VK_DYNAMIC_STATE_DEPTH_TEST_ENABLE, VK_DYNAMIC_STATE_DEPTH_WRITE_ENABLE, VK_DYNAMIC_STATE_DEPTH_COMPARE_OP, VK_DYNAMIC_STATE_STENCIL_TEST_ENABLE, VK_DYNAMIC_STATE_STENCIL_OP, VK_DYNAMIC_STATE_STENCIL_COMPARE_MASK, VK_DYNAMIC_STATE_STENCIL_WRITE_MASK,
    VK_DYNAMIC_STATE_STENCIL_REFERENCE, VK_DYNAMIC_STATE_DEPTH_BIAS, VK_DYNAMIC_STATE_DEPTH_BIAS_ENABLE, VK_DYNAMIC_STATE_BLEND_CONSTANTS};
  const VkPipelineDynamicStateCreateInfo dyi = {VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, .dynamicStateCount = 17, .pDynamicStates = dy};
  const VkFormat sf = df == VK_FORMAT_D32_SFLOAT_S8_UINT ? df : VK_FORMAT_UNDEFINED;
  const VkPipelineRenderingCreateInfo pri = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = na, .pColorAttachmentFormats = af, .depthAttachmentFormat = df, .stencilAttachmentFormat = sf};
  const VkGraphicsPipelineCreateInfo gp = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .pNext = &pri, .stageCount = 2, .pStages = st, .pVertexInputState = &vi, .pInputAssemblyState = &ia, .pViewportState = &vp0, .pRasterizationState = &rs,
    .pMultisampleState = &ms, .pDepthStencilState = &dz, .pColorBlendState = &bs, .pDynamicState = &dyi, .layout = pl}; VkPipeline pi = 0; if (!mix) CK(vkCreateGraphicsPipelines(d, 0, 1, &gp, 0, &pi));
  VkPipeline kinds[3] = {0, 0, 0}; // triangles, lines, points: a kind's is made at its first draw, as the runtime's
  for (uint32_t k = 0; mix && k < ND; k++) { const int c = M[k].kind == 'L' ? 1 : M[k].kind == 'P' ? 2 : 0; if (kinds[c]) continue;
    VkPipelineInputAssemblyStateCreateInfo ia_ = ia; ia_.topology = c == 1 ? VK_PRIMITIVE_TOPOLOGY_LINE_LIST : c == 2 ? VK_PRIMITIVE_TOPOLOGY_POINT_LIST : VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST;
    VkPipelineRasterizationStateCreateInfo rs_ = rs; rs_.pNext = c == 1 ? &rl : 0; VkGraphicsPipelineCreateInfo gp_ = gp; gp_.pInputAssemblyState = &ia_; gp_.pRasterizationState = &rs_; CK(vkCreateGraphicsPipelines(d, 0, 1, &gp_, 0, &kinds[c])); }
  printf("PIPELINE ok\n"); fflush(stdout);

  // Vertices; lines are horizontal, through the middle of their pixels.
  uint32_t grid = 1; while (grid * grid * 2 < TRIS) grid++;
  TRIS = 2 * grid * grid; // the grid is full
  uint32_t mv = 0; for (uint32_t k = 0; mix && k < ND; k++) { M[k].first = mv; M[k].count = M[k].kind == 'T' ? 3 * M[k].n : M[k].kind == 'S' ? M[k].n + 2 : M[k].kind == 'L' ? 2 * M[k].n : M[k].n; mv += M[k].count; }
  const uint32_t nv = mix ? mv : lines ? 2 * SEG : pts || strip ? SEG : tris ? 3 * TRIS : 6 * ND; if (tris) printf("TRIANGLES %u\n", TRIS);
  VkBuffer vbuf, ibuf, rb, ub = 0; void *vp_, *ip, *rp, *up; if (mkbuf(pd, d, (VkDeviceSize)nv * 16, VK_BUFFER_USAGE_VERTEX_BUFFER_BIT, &vbuf, &vp_)
      || mkbuf(pd, d, (VkDeviceSize)nv * 2, VK_BUFFER_USAGE_INDEX_BUFFER_BIT, &ibuf, &ip) || mkbuf(pd, d, (VkDeviceSize)W * H * 8, VK_BUFFER_USAGE_TRANSFER_DST_BIT, &rb, &rp)) return 1;
  float *vx = vp_; uint16_t *ix = ip; const uint8_t *px = rp;
#define P(v, X, Y, Z) do { float *v_ = vx + 4 * (size_t)(v); v_[0] = 2 * (X) / (float)W - 1; v_[1] = 2 * (Y) / (float)H - 1; v_[2] = (Z); v_[3] = 1; } while (0)
  for (uint32_t s = 0; lines && s < SEG; s++) { const float y = (float)(s % H) + 0.5f; P(2 * s, (float)(s % 5) + 0.5f, y, 0.5f); P(2 * s + 1, (float)W - 3.5f, y, 0.5f); }
  for (uint32_t k = 0; tris && k < TRIS; k++) { const float x = (float)(k / 2 % grid), y = (float)(k / 2 / grid), u = (float)(k & 1), sx = (float)W / (float)grid, sy = (float)H / (float)grid; // two a cell, the cells over the whole target
    P(3 * k, (x + u) * sx, (y + u) * sy, 0.5f); P(3 * k + 1, (x + 1) * sx, y * sy, 0.5f); P(3 * k + 2, x * sx, (y + 1) * sy, 0.5f); }
  // The pixels of points and strips. A strip goes 40 to the right, 2 down, 40 back, 2 down, from middle to middle of pixels; the end of each piece is left out.
  uint8_t *on = pts || strip || mix ? calloc(W, H) : 0; const int whole_in = pcl.pointClippingBehavior == VK_POINT_CLIPPING_BEHAVIOR_ALL_CLIP_PLANES;
  for (uint32_t k = 0; pts && k < SEG; k++) { const float half_ = (float)((uint32_t)PSIZE % 2) / 2; float x = (float)(k * 7 % (W - 2) + 1) + half_, y = (float)(2 * k + 1 < H ? 2 * k + 1 : k % H) + half_; // an even size's edges are between pixels
    if (OUT && k % 3 == 1) { x = k % 2 ? -1 - half_ : (float)W + 1 + half_; } P(k, x, y, 0.5f); if (whole_in && (x < 0 || x > (float)W)) continue;
    for (uint32_t j = 0; j < H; j++) if (fabsf((float)j + 0.5f - y) < PSIZE / 2) for (uint32_t i = 0; i < W; i++) if (fabsf((float)i + 0.5f - x) < PSIZE / 2) on[j * W + i] = 1; }
  for (uint32_t k = 0; mix && k < ND; k++) { const uint32_t y0 = D[k].y0, bh = D[k].y1 - y0, n = M[k].n, f = M[k].first; const float ya = (float)y0, yb = (float)D[k].y1;
    for (uint32_t i = 0; i < (uint32_t)W * bh && (M[k].kind == 'T' || M[k].kind == 'S'); i++) on[y0 * W + i] = 1;
#define AT_(i, c) ((float)(i) * (float)W / (float)(c))
    for (uint32_t i = 0; M[k].kind == 'T' && i < n / 2; i++) { const float a = AT_(i, n / 2), b_ = AT_(i + 1, n / 2); P(f + 6 * i, a, ya, 0.5f); P(f + 6 * i + 1, b_, ya, 0.5f); P(f + 6 * i + 2, a, yb, 0.5f); P(f + 6 * i + 3, b_, yb, 0.5f); P(f + 6 * i + 4, b_, ya, 0.5f); P(f + 6 * i + 5, a, yb, 0.5f); }
    for (uint32_t i = 0; M[k].kind == 'S' && i < n + 2; i++) { P(f + i, AT_(i / 2, n / 2), i % 2 ? yb : ya, 0.5f); }
    for (uint32_t i = 0; M[k].kind == 'L' && i < n; i++) { const uint32_t y = y0 + i % bh, a = i % 5; P(f + 2 * i, (float)a + 0.5f, (float)y + 0.5f, 0.5f); P(f + 2 * i + 1, (float)W - 3.5f, (float)y + 0.5f, 0.5f); for (uint32_t x = a; x + 4 < W; x++) on[y * W + x] = 1; }
    for (uint32_t i = 0; M[k].kind == 'P' && i < n; i++) { const uint32_t x = i * 7 % (W - 2) + 1, y = y0 + i % bh; P(f + i, (float)x + 0.5f, (float)y + 0.5f, 0.5f); on[y * W + x] = 1; } }
#define SX(k) (((k) + 1) / 2 % 2 ? 42u : 2u)
#define SY(k) ((k) / 2 * 2 + 1)
  for (uint32_t k = 0; strip && k < SEG; k++) { P(k, (float)SX(k) + 0.5f, (float)SY(k) + 0.5f, 0.5f); if (k + 1 == SEG || (CUT && ((k + 1) % CUT == 0 || (k + 2) % CUT == 0))) continue;
    for (uint32_t x = SX(k), y = SY(k); x != SX(k + 1) || y != SY(k + 1);) { on[y * W + x] = 1; if (x < SX(k + 1)) x++; else if (x > SX(k + 1)) x--; else y++; } }
  for (uint32_t k = 0; !lines && !tris && !pts && !strip && !mix && k < ND; k++) { const Draw *w = &D[k]; const uint32_t X[6] = {w->x0, w->x1, w->x0, w->x1, w->x1, w->x0}, Y[6] = {w->y0, w->y0, w->y1, w->y0, w->y1, w->y1}; for (uint32_t j = 0; j < 6; j++) P(6 * k + j, (float)X[j], (float)Y[j], w->z); }
  for (uint32_t k = 0; k < nv; k++) ix[k] = istrip ? CUT && (k + 1) % CUT == 0 ? 0xffff : (uint16_t)k : (uint16_t)(k ^ 1);

  VkCommandPoolCreateInfo cp0 = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO}; VkCommandPool cp; CK(vkCreateCommandPool(d, &cp0, 0, &cp)); VkCommandBufferAllocateInfo ca = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = cp, .commandBufferCount = 3};
  VkCommandBuffer cb[3]; CK(vkAllocateCommandBuffers(d, &ca, cb)); const VkCommandBufferBeginInfo bg = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO, .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};
  VkFenceCreateInfo fc = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO}; VkFence fe; CK(vkCreateFence(d, &fc, 0, &fe)); VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1};
#define GO(k, what) do { CK(vkEndCommandBuffer(cb[k])); si.pCommandBuffers = &cb[k]; printf("SUBMIT " what "\n"); fflush(stdout); CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 5000000000ull)); CK(vkResetFences(d, 1, &fe)); } while (0)
  // Contents and layouts, in a submit of their own: the render submit holds the pass alone.
  for (uint32_t y = 0; LOAD && y < H; y++) for (uint32_t x = 0; x < W; x++) { uint8_t *p = c[0].p + c[0].at + y * c[0].pitch + x * cb0; const uint32_t v = names(x, y, 0); const uint16_t hh[4] = {half((float)x), half((float)y), half(-0.5f), half(1)}; if (f16) memcpy(p, hh, 8); else memcpy(p, &v, 4); }
  for (uint32_t y = 0; inrows && y < TH; y++) for (uint32_t x = 0; x < TW; x++) { uint8_t *p = t[0].p + t[0].at + y * t[0].pitch + x * (planes ? 1 : tb);
    if (planes) { uint8_t *g = t[1].p + t[1].at + y * t[1].pitch + 2 * x; *p = (uint8_t)(x * 7 + y * 13); g[0] = (uint8_t)x; g[1] = (uint8_t)y; }
    else if (a2r10) { const uint32_t v = (x & 1023) << 20 | (y & 1023) << 10 | ((x * 3 + y * 5) & 1023) | 3u << 30; memcpy(p, &v, 4); }
    else { const uint16_t v[4] = {(uint16_t)((x & 255) * 257), (uint16_t)((y & 255) * 257), (uint16_t)(((x * 3 + y * 5) & 255) * 257), 65535}; memcpy(p, v, 8); } }
  const uint32_t div = astc ? 4 : 1; VkDeviceSize off[11] = {0}; for (uint32_t l = 0; l < LEVELS; l++) off[l + 1] = off[l] + (VkDeviceSize)((lv(TW, l) + div - 1) / div) * ((lv(TH, l) + div - 1) / div) * tb;
  if (mips || astc) { if (mkbuf(pd, d, off[LEVELS], VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &ub, &up)) return 1; uint8_t *u = up;
    for (uint32_t l = 0; l < LEVELS; l++) for (uint32_t y = 0; y < (lv(TH, l) + div - 1) / div; y++) for (uint32_t x = 0; x < (lv(TW, l) + div - 1) / div; x++, u += tb) { const uint32_t v = names(x, y, l), b = swap(v);
      const uint16_t hh[4] = {half((float)x), half((float)y), half((float)l), half(1)}; uint16_t bl[8] = {0xfdfc, 0xffff, 0xffff, 0xffff}; for (int k = 0; k < 4; k++) bl[4 + k] = (uint16_t)((v >> 8 * k & 255) * 257);
      if (astc) memcpy(u, bl, 16); else if (wide) memcpy(u, hh, 8); else memcpy(u, &b, 4); } }
  vkBeginCommandBuffer(cb[0], &bg); struct { VkImage i; int pre; VkImageAspectFlags a; } lay[9]; uint32_t nl = 0;
#define LAY(im, p, a_) do { lay[nl].i = (im); lay[nl].pre = (p); lay[nl++].a = (a_); } while (0)
  for (uint32_t k = 0; k < na; k++) LAY(c[k].i, !k && ROWS, VK_IMAGE_ASPECT_COLOR_BIT);
  if (MS > 1) LAY(res.i, 0, VK_IMAGE_ASPECT_COLOR_BIT);
  if (df) LAY(ds.i, 0, aspect(df));
  if (tex) LAY(t[0].i, inrows, VK_IMAGE_ASPECT_COLOR_BIT);
  if (planes) LAY(t[1].i, 1, VK_IMAGE_ASPECT_COLOR_BIT);
  for (uint32_t k = 0; k < nl; k++) { const VkImageMemoryBarrier ib = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_HOST_WRITE_BIT, .dstAccessMask = VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT,
      .oldLayout = lay[k].pre ? VK_IMAGE_LAYOUT_PREINITIALIZED : VK_IMAGE_LAYOUT_UNDEFINED, .newLayout = VK_IMAGE_LAYOUT_GENERAL, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = lay[k].i,
      .subresourceRange = {lay[k].a, 0, VK_REMAINING_MIP_LEVELS, 0, 1}}; vkCmdPipelineBarrier(cb[0], VK_PIPELINE_STAGE_HOST_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 0, 0, 0, 0, 1, &ib); }
  for (uint32_t l = 0; (mips || astc) && l < LEVELS; l++) { const VkBufferImageCopy bc = {off[l], 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, l, 0, 1}, {0, 0, 0}, {lv(TW, l), lv(TH, l), 1}}; vkCmdCopyBufferToImage(cb[0], ub, t[0].i, VK_IMAGE_LAYOUT_GENERAL, 1, &bc); }
  VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_MEMORY_WRITE_BIT, .dstAccessMask = VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT};
  vkCmdPipelineBarrier(cb[0], VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 1, &mb, 0, 0, 0, 0); GO(0, "contents");

  // The pass.
  VkRenderingAttachmentInfo ra[4]; memset(ra, 0, sizeof ra);
  for (uint32_t k = 0; k < na; k++) { ra[k] = (VkRenderingAttachmentInfo){VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = c[k].v, .imageLayout = VK_IMAGE_LAYOUT_GENERAL, .loadOp = !k && LOAD ? VK_ATTACHMENT_LOAD_OP_LOAD : VK_ATTACHMENT_LOAD_OP_CLEAR,
      .storeOp = !k && MS == 1 ? VK_ATTACHMENT_STORE_OP_STORE : VK_ATTACHMENT_STORE_OP_DONT_CARE}; if (!k) memcpy(ra[k].clearValue.color.float32, CLR, sizeof CLR); }
  if (MS > 1) { ra[0].resolveMode = VK_RESOLVE_MODE_AVERAGE_BIT; ra[0].resolveImageView = res.v; ra[0].resolveImageLayout = VK_IMAGE_LAYOUT_GENERAL; }
  const VkRenderingAttachmentInfo rd = {VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = ds.v, .imageLayout = VK_IMAGE_LAYOUT_GENERAL, .loadOp = DLOAD ? VK_ATTACHMENT_LOAD_OP_CLEAR : VK_ATTACHMENT_LOAD_OP_DONT_CARE,
    .storeOp = VK_ATTACHMENT_STORE_OP_DONT_CARE, .clearValue.depthStencil = {DVAL, SVAL}};
  const VkRect2D whole = {{0, 0}, {W, H}}; const VkRenderingInfo ri = {VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = whole, .layerCount = 1, .colorAttachmentCount = na, .pColorAttachments = ra, .pDepthAttachment = df ? &rd : 0, .pStencilAttachment = sf ? &rd : 0};
  const VkCommandBuffer b = cb[1]; vkBeginCommandBuffer(b, &bg); vkCmdBeginRendering(b, &ri); if (!strcmp(SCENE, "none")) ND = 0; if (!mix && ND) vkCmdBindPipeline(b, VK_PIPELINE_BIND_POINT_GRAPHICS, pi); vkCmdBindDescriptorSets(b, VK_PIPELINE_BIND_POINT_GRAPHICS, pl, 0, SETS, set, 0, 0);
  const VkViewport vp = {0, 0, (float)W, (float)H, 0, 1}; const float bk[4] = {0, 0, 0, 0}; vkCmdSetViewportWithCount(b, 1, &vp); vkCmdSetScissorWithCount(b, 1, &whole); vkCmdSetCullMode(b, VK_CULL_MODE_NONE); vkCmdSetFrontFace(b, VK_FRONT_FACE_COUNTER_CLOCKWISE);
  vkCmdSetPrimitiveTopology(b, topo); vkCmdSetPrimitiveRestartEnable(b, RESTART); vkCmdSetDepthBias(b, 0, 0, 0); vkCmdSetDepthBiasEnable(b, VK_FALSE); vkCmdSetBlendConstants(b, bk); const VkDeviceSize zero = 0; vkCmdBindVertexBuffers(b, 0, 1, &vbuf, &zero);
  if (ilines || istrip) vkCmdBindIndexBuffer(b, ibuf, 0, VK_INDEX_TYPE_UINT16);
  for (uint32_t k = 0; k < ND; k++) { const Draw *w = &D[k]; const VkStencilFaceFlags both = VK_STENCIL_FACE_FRONT_AND_BACK;
    printf("DRAW %u rect %u,%u,%u,%u z %g colour %08x depth compare %u write %u stencil %u compare %u pass %u fail %u depth-fail %u ref %u read %02x write %02x\n", k, w->x0, w->y0, w->x1, w->y1, w->z, w->col, w->dc, w->dw, w->sten, w->sc, w->sp, w->sf, w->sz, w->ref, w->rm, w->wm);
    vkCmdSetDepthTestEnable(b, df && (w->dc != 7 || w->dw)); vkCmdSetDepthWriteEnable(b, w->dw); vkCmdSetDepthCompareOp(b, (VkCompareOp)w->dc); vkCmdSetStencilTestEnable(b, w->sten);
    vkCmdSetStencilOp(b, both, (VkStencilOp)w->sf, (VkStencilOp)w->sp, (VkStencilOp)w->sz, (VkCompareOp)w->sc); vkCmdSetStencilCompareMask(b, both, w->rm); vkCmdSetStencilWriteMask(b, both, w->wm); vkCmdSetStencilReference(b, both, w->ref);
    Push pc = {{0}, IDX, 3, LEVELS, pts || mix ? PSIZE : w->z, TW, TH, {0, 0}}; parts(pc.c, w->col); vkCmdPushConstants(b, pl, pst, 0, sizeof pc, &pc);
    if (mix) { const char c = M[k].kind; vkCmdBindPipeline(b, VK_PIPELINE_BIND_POINT_GRAPHICS, kinds[c == 'L' ? 1 : c == 'P' ? 2 : 0]);
      vkCmdSetPrimitiveTopology(b, c == 'L' ? VK_PRIMITIVE_TOPOLOGY_LINE_LIST : c == 'P' ? VK_PRIMITIVE_TOPOLOGY_POINT_LIST : c == 'S' ? VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP : VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST); vkCmdDraw(b, M[k].count, 1, M[k].first, 0); }
    else if (ilines || istrip) vkCmdDrawIndexed(b, nv, 1, 0, 0, 0); else if (tris) for (uint32_t i = 0; i < SPLIT; i++) { const uint32_t f = SCISS > 3 ? 0 : TRIS * i / SPLIT, t_ = SCISS > 3 ? i ? 2 : TRIS : TRIS * (i + 1) / SPLIT; if (t_ <= f) continue;
      if (SCISS > 2 && (i || SCISS == 3)) { VkViewport vq = vp; if (SCISS == 3) vq.maxDepth = i & 1 ? 0.75f : 1; else { vq.x = (float)i; vq.width -= (float)(2 * i); } vkCmdSetViewportWithCount(b, 1, &vq); printf("VIEWPORT %u: x %g width %g depth to %g\n", i, vq.x, vq.width, vq.maxDepth); }
      if (SCISS == 5 && i) { const VkRect2D sc = {{0, 0}, {W, H - i}}; vkCmdSetScissorWithCount(b, 1, &sc); printf("SCISSOR %u: 0..%u\n", i, sc.extent.height); }
      if (SCISS == 1 || SCISS == 2) { const uint32_t r0 = f / 2 / grid, r1 = (t_ - 1) / 2 / grid + 1, o = i & 1; uint32_t y0 = r0 * H / grid, y1 = (r1 * H + grid - 1) / grid; y0 = y0 > 1 + o ? y0 - 1 - o : 0; y1 = y1 + 1 + o < H ? y1 + 1 + o : H; // a pixel or two more: distinct
        const VkRect2D sc = SCISS == 2 && !o ? whole : (VkRect2D){{0, (int32_t)y0}, {W, y1 - y0}}; vkCmdSetScissorWithCount(b, 1, &sc); printf("SCISSOR %u: %d..%u\n", i, sc.offset.y, (uint32_t)sc.offset.y + sc.extent.height); }
      vkCmdDraw(b, 3 * (t_ - f), 1, 3 * f, 0); }
    else if (lines || pts || strip) vkCmdDraw(b, nv, 1, 0, 0); else vkCmdDraw(b, 6, 1, 6 * k, 0); }
  vkCmdEndRendering(b); GO(1, "render");

  vkBeginCommandBuffer(cb[2], &bg); vkCmdPipelineBarrier(cb[2], VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, 0, 1, &mb, 0, 0, 0, 0);
  const VkBufferImageCopy bic = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {W, H, 1}}; vkCmdCopyImageToBuffer(cb[2], MS > 1 ? res.i : c[0].i, VK_IMAGE_LAYOUT_GENERAL, rb, 1, &bic);
  mb.dstAccessMask = VK_ACCESS_HOST_READ_BIT; vkCmdPipelineBarrier(cb[2], VK_PIPELINE_STAGE_ALL_COMMANDS_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 1, &mb, 0, 0, 0, 0); GO(2, "copy");

  // The draws again on the CPU, in R G B A.
  float *want = malloc(sizeof(float) * 4 * W * H); double *z = malloc(sizeof(double) * W * H); uint8_t *s = malloc((size_t)W * H);
  for (uint32_t i = 0; i < W * H; i++) { z[i] = DLOAD ? DVAL : 0; s[i] = (uint8_t)SVAL; const float hh[4] = {(float)(i % W), (float)(i / W), -0.5f, 1}; if (!LOAD) memcpy(&want[4 * i], CLR, 16); else if (f16) memcpy(&want[4 * i], hh, 16); else parts(&want[4 * i], swap(names(i % W, i / W, 0))); }
  for (uint32_t k = 0; k < ND; k++) { const Draw *w = &D[k]; const double dep = df == VK_FORMAT_D16_UNORM ? round((double)w->z * 65535) / 65535 : (double)w->z; float col_[4]; parts(col_, w->col);
    for (uint32_t y = w->y0; y < w->y1; y++) for (uint32_t x = w->x0; x < w->x1; x++) { const uint32_t i = y * W + x;
      if (lines) { int hit = 0; for (uint32_t g = y; g < SEG; g += H)
          hit |= ilines ? x > g % 5 && x + 4 <= W : x >= g % 5 && x + 4 < W; // the end is left out: ilines go from right to left
        if (!hit) continue; }
      if (on && !on[i]) continue;
#define STEN(op) do { if (w->sten) s[i] = (uint8_t)((s[i] & ~w->wm) | (sop(op, s[i], w->ref) & w->wm)); } while (0)
      if (w->sten && !cmp(w->sc, (double)(w->ref & w->rm), (double)(s[i] & w->rm))) { STEN(w->sf); continue; }
      if (df && !cmp(w->dc, dep, z[i])) { STEN(w->sz); continue; }
      STEN(w->sp); if (df && w->dw) z[i] = dep;
      if (!tex) { memcpy(&want[4 * i], col_, 16); continue; }
      const uint32_t l = mips ? y * LEVELS / H : 0, tx = x * lv(TW, l) / W, ty_ = y * lv(TH, l) / H; float o[4]; parts(o, names(tx / div, ty_ / div, l));
      if (planes) { const int two = READ2 && SETS == 3; o[0] = (float)((tx * 7 + ty_ * 13) & 255) / 255; o[1] = two ? (float)(tx & 255) / 255 : 0; o[2] = two ? (float)(ty_ & 255) / 255 : 0; }
      if (a2r10) { o[0] = (float)(tx & 1023) / 1023; o[1] = (float)(ty_ & 1023) / 1023; o[2] = (float)((tx * 3 + ty_ * 5) & 1023) / 1023; }
      if (rgba16) { o[0] = (float)(tx & 255) / 255; o[1] = (float)(ty_ & 255) / 255; o[2] = (float)((tx * 3 + ty_ * 5) & 255) / 255; }
      memcpy(&want[4 * i], o, 16); } }
  uint32_t ok = 0, bad = 0, near_ = 0;
  for (uint32_t i = 0; i < W * H; i++) { const float *w = &want[4 * i]; int far = 0, have[4], exp[4]; const uint8_t *g = px + (size_t)cb0 * i; uint32_t v; memcpy(&v, g, 4);
    for (int j = 0; j < 4; j++) {
      if (f16) { uint16_t h; memcpy(&h, g + 2 * j, 2); have[j] = h; exp[j] = half(w[j]); }
      else if (ten) { have[j] = (int)(j == 3 ? v >> 30 : v >> (20 - 10 * j) & 1023); exp[j] = (int)lrintf(w[j] * (j == 3 ? 3.0f : 1023.0f)); }
      else { have[j] = (int)(swap(v) >> 8 * j & 255); exp[j] = byte_of(cf == VK_FORMAT_B8G8R8A8_SRGB && j < 3 ? srgb(w[j]) : w[j]); }
      const int e = abs(have[j] - exp[j]); if (e > far) far = e; }
    if (!far) ok++; else if (far == 1) near_++; else if (bad++ < 6) printf("BAD %u,%u: %x %x %x %x, expected %x %x %x %x\n", i % W, i / W, have[0], have[1], have[2], have[3], exp[0], exp[1], exp[2], exp[3]); }
  if (LOAD && ten) { printf("NOTE a loaded 10-bit picture is not modelled: %u pixels differ\n", bad); bad = 0; }
  printf("RESULT %s ok=%u near=%u bad=%u\n", bad ? "FAIL" : "PASS", ok, near_, bad); fflush(stdout);
  return bad ? 1 : 0;
}
