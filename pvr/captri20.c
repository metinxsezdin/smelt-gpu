// captri20 = captri19 plus what iOS's own UI passes need (batch capui1: sh/gencapui.py, UICAP-NOTES.md). Without these options the Vulkan calls
// are captri19's.
//   dyn      how the pass is made. 0: a VkRenderPass (captri19). 1: dynamic rendering (vkCmdBeginRendering, Vulkan 1.3), as metal2vulkan's
//            runtime does; the images change layout in a submit of their own before it. Each number adds one thing of that runtime:
//            2 the attachment feedback loop (3 extensions, the images' usage, its dynamic state off)  3 VK_EXT_shader_tile_image
//            4 the pipeline linked from two graphics pipeline libraries (vertex; fragment + output)  5 its 17 dynamic states
//            6 every image of the pass in the general layout, with VK_KHR_unified_image_layouts where the device has it (the runtime does so then)
//   zclr     1: attachments 1.. are cleared to zero (the runtime clears a colour Metal does not load to zero)
//   tlevels / tlevel   colour 0 is level `tlevel` of an image of `tlevels` levels, optimal, not compressed; width/height are the level's,
//            the image's are those << tlevel. Its memory is mapped when it can be
//   ds8      1: a D32_SFLOAT_S8_UINT attachment, stored nowhere (needs dyn). dsclr 1: cleared (0: DONT_CARE)
//            sten 1: stencil test NOT_EQUAL against sref, REPLACE on pass (needs dsclr=1: the stencil is 0, so the draw passes)
//   attfmts  also rg32f
//   levels   texture 1 has this many levels, each filled by its own copy (TLVLAYOUT: a linear image's places). RESULT SKIP when the driver
//            makes no such image. baselv / viewlv: the view's first level and their number (default all)
//   pattern  also lvl: texel (x, y) of level l = R x & 255, G y & 255, B (x >> 8 & 3) | (y >> 8 & 3) << 2 | l << 4, A 255
//   check    also lvl: band b of the view's n levels (row y * n / H) shows level b, texel (x * w / W, y * h / H) of it
//   texexport 1: the texture's memory can be exported (opaque fd)      texdump PATH: its mapped bytes, after the render
//   ahbmip   1: texture 1 lies in an AHardwareBuffer with a full chain of levels, for the GPU and the CPU; 2: for the GPU alone
//   mipq     1: print what the driver and gralloc say about images of several levels, RESULT QUERY, no device
//   half=1   also with natt>1 for colour 0 (dyn), fpre= too: with preload=1 the CPU writes those four halves, else a rendering of colour 0 alone
//   check=samp also texfmt=rg8
// captri19 (= captri4 of 4531c2a, used by batches 14-24, + pipes / many draws) = captri2 (unchanged when no batch-10 option is given) plus batch-10 options (sh/gencap10.py, ATTACH-NOTES):
//   half     1: RGBA16F colour 0 check (fmt0=rgba16f natt=1): reads 8 bytes per pixel and compares the four halves with
//            the expectation from float arithmetic, rounded to nearest-even half; tol = allowed half ULPs. No clamping.
//   fpre     r,g,b,a (half=1, ldmask=1, natt=1): known contents first. A clear-only render pass with these values runs in
//            its own submit ("SUBMIT prefill"), then the load pass starts from them (initial layout colour attachment)
//   fcol / fcol2 / fclr   r,g,b,a floats (any value, e.g. 1.5,-0.25): colour of draw 1 / draw 2 / clear of colour 0
//            (default: colour/colour2 bytes / 255, and the usual clear 0,0,0x40/255,1)
//   fmt0     format of colour attachment 0: rgba16f or r32f (rgba8/bgra8 still with format=); readatt=0 needs a 4-byte format
//   trmask   bit i: attachment i TRANSIENT + lazily allocated memory + storeOp DONT_CARE (transient=1 = all but 0)
//   ldmask   bit i: loadOp LOAD (contents undefined: the shader must cover and overwrite what is checked)
//   dcmask   bit i: loadOp DONT_CARE         stmask  bit i: storeOp DONT_CARE without TRANSIENT usage (memory still bound)
//   A transient attachment may be the input attachment (inattk): iOS reads memoryless attachments in place.
//   inattk2  second input attachment (set 0 binding 3, input_attachment_index 1); needs inatt=1 and inattk2 != inattk
//   nocheck  1: no copy back and no picture check (passes where no attachment is a stored 4-byte format)
// captri2 = captri.c (batch 4, unchanged when no batch-6 option is given) plus batch-6 options (sh/gencap6.py,
// TEXTURE-NOTES 11). Batch-6 options:
// Batch capshare options (sh/gencapshare.py, EXTERNAL-MEMORY.md); without them the Vulkan calls are the old ones:
//   ahb      1: colour attachment 0 lies in an AHardwareBuffer with CPU use, i.e. in rows (tiling= stays optimal, as Vulkan asks for
//            an imported buffer). All its bytes are 0x5a before the pass. After the copy the buffer is read through a CPU lock and
//            must equal the copied picture; PADDING tells whether the GPU wrote behind the rows' last pixel
//   texahb   1: texture 1 lies in an AHardwareBuffer, written through a CPU lock, 0x5a behind the last texel of each row
//            sRGB in an AHardwareBuffer is a BGRA8 image with a mutable format and an sRGB view
//   wantpad  1: every AHardwareBuffer's rows must be longer than its width, 0: exactly as long. Otherwise RESULT FAIL
//   preload  1: colour attachment 0 (ldmask bit 0; ahb=1, or tiling=linear host=1) is filled by the CPU before the pass with pattern
//            code; pixels the draw does not cover must still hold it
//   texfmt   also r32f (texel (x, y) = y * texw + x; the shader returns the number's bytes 0-2, and 255), bgra8srgb
//   pattern  also code: R = x & 255, G = y & 255, B = x >> 8 | (y >> 8) << 4, A 255 (names its texel) and hash: neighbours
//            differ strongly in all four bytes
//   check    samp: every pixel against texture 1 sampled at gl_FragCoord.xy / (W, H), computed here for filter=nearest and =linear
//            (one level, clamp to edge), sRGB decoded before filtering; RGBA8 target covered by one draw
//   texfmt   also rgba16f (R16G16B16A16_SFLOAT, texel c/255 as half), astc (ASTC_4x4_UNORM_BLOCK, one void-extent block
//            per 4x4 texels holding texel(bx, by) of the pattern; enables textureCompressionASTC_LDR), a8 (R8_UNORM with
//            view swizzle 0,0,0,R: what an A8 texture is on Vulkan 1.1)
//   swz      view swizzle, 4 letters of r g b a 0 1 (identity default; a8: 000r)
//   minf/magf nearest|linear (default: filter=)     addru/addrv 0-3 (default: addr=)   border tb|ob|ow (default ow)
//   unnorm   1: unnormalizedCoordinates (needs min=mag filter, clamp modes; the shader passes texel coordinates)
//   mipmode  nearest|linear    lodbias  sampler mipLodBias (float)   maxlod (float, default 0)   aniso 1-16 (>1 enables samplerAnisotropy)
//   tex2     1: second texture + its own sampler (nearest, clamp) at set 0 binding 1; 2: same, sharing the first sampler
//   tex2w/tex2h (default 2x2), texcol2 (solid texel, default 0xff20c040)
//   uprow    upload staging row length in texels (bufferRowLength; > texw), the TQ source pitch
//   blend    also 3 premultiplied (ONE, ONE_MINUS_SRC_ALPHA, rgb and a), 4 SRC_COLOR/ONE_MINUS_SRC_COLOR (a ONE/ZERO),
//            5 DST_ALPHA/ZERO (a ONE/ZERO), 6 CONSTANT_COLOR/ONE_MINUS_CONSTANT_COLOR, constants (0.25,0.5,0.75,1) (a: CONSTANT_ALPHA)
//            7 erase (capst): ZERO, ONE_MINUS_SRC_ALPHA (rgb and a); half=1 models blend 1, 2, 3 and 7
//   fmt0     also a2r10 (A2R10G10B10_UNORM_PACK32) and a2b10 (A2B10G10R10_UNORM_PACK32) (capfmt): needs expect= and expclr=
//            bgra8srgb (B8G8R8A8_SRGB, capfmt81, MTLPixelFormat 81): same rules, memory words B,G,R,A bytes, tol per byte
//            (and expect1= with draws=2) as memory words; tol= then counts per field (10,10,10,2 bits), no byte swap
//   expclr   memory word expected where only the clear is (capfmt; any fmt0)
//   fmtq     1 (capfmt): print FORMATQ (optimal/linear features, COLOR_ATTACHMENT and _BLEND bits) of A2R10G10B10, A2B10G10R10
//            and R32_SFLOAT (+ R8G8B8A8 for reference), then RESULT QUERY and exit 0 before any device is made
//   fmtchk   1 (capfmt): colour 0 format must have COLOR_ATTACHMENT (and _BLEND when blend!=0) in optimal tiling, else
//            RESULT SKIP and exit 0 (clean, before vkCreateDevice)
//   texfmt   also rg8 (capst): R8G8_UNORM, 2 bytes per texel (R, G), read back R,G,0,1
//   wmask    colour write mask (default 0xf), on every attachment
//   attbl    b0,b1,b2 (capmix): blend mode (0-7 as blend=) per colour attachment, on the blend pipeline (the last one;
//            with draws=2 draw 1 stays opaque); the check then models attbl[readatt]. Needs natt>=2, no blend=
//   attwm    m0,m1,m2 (capmix): colour write mask per attachment (every pipeline); the check models attwm[readatt]
//   half     also readatt=k (capmix) when attachment k is rgba16f (natt>1, draws=1): k's clear is the usual 0,0,0x40/255,1
//   natt     colour attachments 1-3 (location k); attfmts formats of attachments 1.. (comma list of rgba8 bgra8 rgba16f r32f,
//            default rgba8); transient 1: attachments 1.. are TRANSIENT, lazily allocated if such memory exists (printed),
//            storeOp DONT_CARE (memoryless in Metal terms)
//   readatt  attachment copied back and checked (default 0; must be a 4-byte format; r32f: words are float bits, clear 0)
//   inatt    1: set 0 binding 2 = input attachment of attachment `inattk` (default 0), self-dependency BY_REGION, layout
//            GENERAL; with draws=2 a BY_REGION barrier between the draws (framebuffer fetch / [[color(n)]])
//   expect1  word for pixels covered only by the first draw (draws=2), default its colour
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
//   texhv    1: optimal texture (texture 1) in a host-visible memory type (DEVICE_LOCAL|HOST_VISIBLE first), mapped, so
//            vadump_gfx can read its texel pages (default 0: device-local, NOREAD in the dump); still filled by a staging copy
//   texstorage 1: texture 1 also gets VK_IMAGE_USAGE_STORAGE_BIT (needs the STORAGE_IMAGE format feature)
//   texmutable 1: texture 1 created with VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT
//   texnocomp  1: texture 1 chained VkImageCompressionControlEXT DISABLED (VK_EXT_image_compression_control); RESULT SKIP
//              before vkCreateDevice when the driver does not expose the extension or its feature
//   texmap   1 (default): map the image memory when its type is host-visible, so vadump/fulllog see it; 0: do not
//   filter   nearest (default) | linear (mag and min; mipmap mode nearest, one level)
//   addr     0 repeat (default), 1 mirrored repeat, 2 clamp to edge, 3 clamp to border (border opaque white)
//   pattern  solid (default: every texel = texcol, R,G,B,A bytes like colour) | grad: texel (x, y) =
//            R (16 + 32x) & 255, G (16 + 32y) & 255, B (8x + 3y + 64) & 255, A 255 (r8 stores only R)
//            | idx: texel (x, y) = R x & 255, G y & 255, B (y * texw + x) & 255, A 0xff (linear index readable in memory)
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
//   pipes    2-3: pipelines from tri.frag.spv, tri_p1.frag.spv, tri_p2.frag.spv; draw d uses d % pipes (draws >= pipes, no blend)
//   draws    up to 64 (above 2 needs nocheck=1); 2: a second draw in the same render pass, triangle base pos2 (default 3), colour colour2 (default 0xff00ff00)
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
// Build: aarch64-linux-android33-clang -O2 -s -Wall -Wextra -Werror captri20.c -o captri -lvulkan -lnativewindow -lm
#define _GNU_SOURCE // process_vm_readv
#define VK_USE_PLATFORM_ANDROID_KHR
#include <android/hardware_buffer.h>
#include <vulkan/vulkan.h>
#include <sys/uio.h>
#include <unistd.h>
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
static uint32_t TEX = 0, TW = 1, TH = 1, TFMT = 0, TLIN = 0, THOST = 0, TMAP = 1, TFILT = 0, TADDR = 0, TPAT = 0, TCOL = 0xc3965a21u, TEXHV = 0, TSTOR = 0, TMUT = 0, TNOCOMP = 0;
static uint32_t EXPECT = 0, HAVE_EXPECT = 0, CHECKTEX = 0, TOL = 0, BLEND = 0, SCX = 0, SCY = 0, SCW = 0, SCH = 0, HAVE_SC = 0, DYNSC = 0;
static uint32_t PIPES = 1, DRAWS = 1, POS2 = 3, COLOUR2 = 0xff00ff00u, INDEX = 0, VCOMP = 2, VSTRIDE = 0, VOFF = 0, VLOC = 0, VATTR2 = 0, VRATE = 0, PC3 = 0;
static int NEWOPT = 0;
// batch 6
static uint32_t MINF = 9, MAGF = 9, ADDRU = 9, ADDRV = 9, BORDER = VK_BORDER_COLOR_FLOAT_OPAQUE_WHITE, UNNORM = 0, MIPMODE = 0, ANISO = 1;
static float LODBIAS = 0, MAXLOD = 0; static char SWZ[5] = "";
static uint32_t TEX2 = 0, T2W = 2, T2H = 2, T2COL = 0xff20c040u, UPROW = 0, WMASK = 0xf, NATT = 1, AFMT[4] = {0, 0, 0, 0}, TRANSIENT = 0;
static int ATTBL[3] = {-1, -1, -1}, HAVE_ATTBL = 0; static uint32_t ATTWM[3] = {16, 16, 16};
static uint32_t READATT = 0, INATT = 0, INATTK = 0, EXPECT1 = 0, HAVE_EXPECT1 = 0;
static uint32_t HALF = 0, HAVE_FCOL = 0, HAVE_FCOL2 = 0, HAVE_FCLR = 0;
static float FCOL[4], FCOL2[4], FCLR[4], FPRE[4]; static uint32_t HAVE_FPRE = 0;
static int fquad(const char *e, float *o) { return sscanf(e, "%f,%f,%f,%f", &o[0], &o[1], &o[2], &o[3]) == 4; }
static uint16_t f2h(float f) { // round to nearest even, IEEE half; overflow to inf, NaN kept
  uint32_t x; memcpy(&x, &f, 4); uint32_t sgn = x >> 16 & 0x8000, e = x >> 23 & 0xff, m = x & 0x7fffff;
  if (e == 0xff) return (uint16_t)(sgn | 0x7c00 | (m ? 0x200 : 0));
  int ee = (int)e - 127 + 15;
  if (ee >= 31) return (uint16_t)(sgn | 0x7c00);
  if (ee <= 0) { if (ee < -10) return (uint16_t)sgn; m |= 0x800000; uint32_t sh = (uint32_t)(14 - ee), h = m >> sh, r = m & ((1u << sh) - 1), half = 1u << (sh - 1);
    if (r > half || (r == half && (h & 1))) h++; return (uint16_t)(sgn | h); }
  uint32_t h = (uint32_t)ee << 10 | m >> 13, r = m & 0x1fff;
  if (r > 0x1000 || (r == 0x1000 && (h & 1))) h++;
  return (uint16_t)(sgn | h); }
static float h2f(uint16_t h) { uint32_t e = h >> 10 & 31, m = h & 1023; float v = e == 0 ? ldexpf((float)m, -24) : e == 31 ? (m ? NAN : INFINITY) : ldexpf((float)(m | 1024), (int)e - 25);
  return h >> 15 ? -v : v; }
static uint32_t EXPCLR = 0, HAVE_EXPCLR = 0, FMTQ = 0, FMTCHK = 0;
static uint32_t FMT0 = 9, TRM = 0, LDM = 0, DCM = 0, STM = 0, INATTK2 = 9, NOCHECK = 0;
static VkFormat afmt(uint32_t k) { return k == 7 ? VK_FORMAT_R32G32_SFLOAT : k == 6 ? VK_FORMAT_B8G8R8A8_SRGB : k == 4 ? VK_FORMAT_A2R10G10B10_UNORM_PACK32 : k == 5 ? VK_FORMAT_A2B10G10R10_UNORM_PACK32 : k == 1 ? VK_FORMAT_B8G8R8A8_UNORM : k == 2 ? VK_FORMAT_R16G16B16A16_SFLOAT : k == 3 ? VK_FORMAT_R32_SFLOAT : VK_FORMAT_R8G8B8A8_UNORM; }
static uint16_t half(float f) { // f in [0, 1]; values below 2^-14 (never used: texels are 0 or >= 1/255... 0 only) flush to 0
  if (f < 6.2e-5f) return 0; uint32_t b; memcpy(&b, &f, 4); uint32_t e = (b >> 23 & 255) - 127 + 15, m = b & 0x7fffff;
  uint32_t h = e << 10 | m >> 13; if (m >> 12 & 1) h++; return (uint16_t)h; } // round half up on the dropped bits
static uint32_t swaprb(uint32_t w) { return (w & 0xff00ff00u) | (w >> 16 & 0xff) | (w & 0xff) << 16; }
static const char *DIR = ".";
// batch capui
static uint32_t DYN = 0, ZCLR = 0, TLEVELS = 1, TLEVEL = 0, DS8 = 0, DSCLR = 0, STEN = 0, SREF = 1, LEVELS = 1, BASELV = 0, VIEWLV = 0, TEXEXP = 0, AHBMIP = 0, MIPQ = 0;
static const char *TEXDUMP = 0;
#ifdef __ANDROID__
static int readsafe(void *to, const void *from, size_t n) { struct iovec l = {to, n}, m = {(void *)(uintptr_t)from, n}; return process_vm_readv(getpid(), &l, 1, &m, 1, 0) == (ssize_t)n; }
#else // the Mac's build only checks options
static int readsafe(void *to, const void *from, size_t n) { memcpy(to, from, n); return 1; }
#endif
static uint32_t lv(uint32_t n, uint32_t l) { return n >> l ? n >> l : 1; }
static uint32_t lvltexel(uint32_t x, uint32_t y, uint32_t l) { return (x & 255) | (y & 255) << 8 | ((x >> 8 & 3) | (y >> 8 & 3) << 2 | l << 4) << 16 | 0xffu << 24; }
static int hasext(VkPhysicalDevice pd, const char *want) {
  uint32_t ne = 512; static VkExtensionProperties ep[512]; vkEnumerateDeviceExtensionProperties(pd, 0, &ne, ep);
  for (uint32_t i = 0; i < ne; i++) if (!strcmp(ep[i].extensionName, want)) return 1;
  return 0;
}
// batch capshare
static uint32_t AHBT = 0, TAHB = 0, WANTPAD = 9, PRELOAD = 0; static int WRONGPAD = 0;
typedef struct { AHardwareBuffer *b; uint32_t stride, bpp; } Ahb; // stride in pixels
#define AHB_CPU (AHARDWAREBUFFER_USAGE_CPU_READ_OFTEN | AHARDWAREBUFFER_USAGE_CPU_WRITE_OFTEN)
static int is_srgb(VkFormat f) { return f == VK_FORMAT_B8G8R8A8_SRGB; }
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
static uint32_t codeword(uint32_t x, uint32_t y) { return (x & 255) | (y & 255) << 8 | ((x >> 8 & 15) | (y >> 8 & 15) << 4) << 16 | 0xffu << 24; }
static uint32_t texel(uint32_t x, uint32_t y) {
  if (!TPAT) return TCOL;
  if (TPAT == 3) return codeword(x, y);
  if (TPAT == 4) { uint32_t t = (x + 1) * 73856093u ^ (y + 1) * 19349663u; t ^= t >> 13; t *= 0x5bd1e995u; return t ^ t >> 15; }
  if (TPAT == 2) return (x & 255) | (y & 255) << 8 | ((y * TW + x) & 255) << 16 | 0xffu << 24;
  return ((16 + 32 * x) & 255) | ((16 + 32 * y) & 255) << 8 | ((8 * x + 3 * y + 64) & 255) << 16 | 0xffu << 24;
}
// What the shader reads back for a texel (r8: R,0,0,1).
static uint32_t swzapply(uint32_t t) {
  if (!SWZ[0]) return t; uint32_t o = 0;
  for (int i = 0; i < 4; i++) { char c = SWZ[i]; uint32_t v = c == '0' ? 0 : c == '1' ? 255 : t >> 8 * (c == 'r' ? 0 : c == 'g' ? 1 : c == 'b' ? 2 : 3) & 255; o |= v << 8 * i; }
  return o; }
static uint32_t texel_read(uint32_t x, uint32_t y) {
  uint32_t t = TFMT == 4 ? texel(x / 4, y / 4) : texel(x, y);
  if (TFMT == 2 || TFMT == 5) t = (t & 0xff) | 0xff000000u;   // R8 reads R,0,0,1 before the view swizzle
  else if (TFMT == 9) t = (t & 0xffff) | 0xff000000u;       // RG8 reads R,G,0,1
  return swzapply(t); }

// check=samp: channel c of texel (x, y) as the sampler returns it, then the pixel the RGBA8 target must hold.
static float chan(uint32_t x, uint32_t y, int c) {
  uint32_t v = texel(x, y) >> 8 * c & 255; float f = (float)v / 255.0f;
  if (TFMT == 3) return h2f(half(f));
  if (TFMT == 9 && c > 1) return c == 3;
  if (TFMT == 11 && c < 3) return f <= 0.04045f ? f / 12.92f : powf((f + 0.055f) / 1.055f, 2.4f);
  return f;
}
static uint32_t sampled(uint32_t px, uint32_t py) {
  if (TFMT == 10) { uint32_t n = (uint32_t)((uint64_t)(2 * py + 1) * TH / (2 * H)) * TW + (uint32_t)((uint64_t)(2 * px + 1) * TW / (2 * W)); return n | 0xff000000u; }
  uint32_t o = 0;
  if (!MAGF) { // nearest: whole numbers only
    uint32_t x = (uint32_t)((uint64_t)(2 * px + 1) * TW / (2 * W)), y = (uint32_t)((uint64_t)(2 * py + 1) * TH / (2 * H));
    for (int c = 0; c < 4; c++) o |= (uint32_t)(chan(x, y, c) * 255.0f + 0.5f) << 8 * c;
    return o;
  }
  float u = (float)(2 * px + 1) * (float)TW / (float)(2 * W) - 0.5f, v = (float)(2 * py + 1) * (float)TH / (float)(2 * H) - 0.5f;
  float fx = floorf(u), fy = floorf(v), a = u - fx, b = v - fy;
#define CLAMPI(t, n) (uint32_t)((t) < 0 ? 0 : (t) > (float)(n) - 1 ? (float)(n) - 1 : (t))
  uint32_t x0 = CLAMPI(fx, TW), x1 = CLAMPI(fx + 1, TW), y0 = CLAMPI(fy, TH), y1 = CLAMPI(fy + 1, TH);
  for (int c = 0; c < 4; c++) {
    float r = (chan(x0, y0, c) * (1 - a) + chan(x1, y0, c) * a) * (1 - b) + (chan(x0, y1, c) * (1 - a) + chan(x1, y1, c) * a) * b;
    o |= (uint32_t)(r * 255.0f + 0.5f) << 8 * c;
  }
  return o;
}
static uint32_t blendw(uint32_t s, uint32_t d) {
  uint32_t o = 0; float sa = (float)(s >> 24) / 255.0f;
  for (int i = 0; i < 4; i++) {
    float sc = (float)(s >> 8 * i & 255) / 255.0f, dc = (float)(d >> 8 * i & 255) / 255.0f, r;
    static const float K[4] = {0.25f, 0.5f, 0.75f, 1.0f}; float da = (float)(d >> 24) / 255.0f;
    if (BLEND == 1) r = i < 3 ? sc * sa + dc * (1 - sa) : sc + dc * (1 - sa);
    else if (BLEND == 2) r = sc + dc;
    else if (BLEND == 3) r = sc + dc * (1 - sa);
    else if (BLEND == 4) r = i < 3 ? sc * sc + dc * (1 - sc) : sc;
    else if (BLEND == 5) r = i < 3 ? sc * da : sc;
    else if (BLEND == 7) r = dc * (1 - sa);
    else r = sc * K[i] + dc * (1 - K[i]);
    if (r > 1) r = 1;
    if (!(WMASK >> i & 1)) r = dc;
    o |= (uint32_t)(r * 255.0f + 0.5f) << 8 * i;
  }
  return o;
}
static uint32_t maxdiff10(uint32_t a, uint32_t b) { // A2 10:10:10 words: largest difference of the four fields
  uint32_t m = 0; for (int i = 0; i < 4; i++) { uint32_t sh = 10 * i, mk = i < 3 ? 1023 : 3; int d = (int)(a >> sh & mk) - (int)(b >> sh & mk); if (d < 0) d = -d; if ((uint32_t)d > m) m = (uint32_t)d; }
  return m;
}
static uint32_t maxdiff(uint32_t a, uint32_t b) {
  uint32_t m = 0; for (int i = 0; i < 4; i++) { int d = (int)(a >> 8 * i & 255) - (int)(b >> 8 * i & 255); if (d < 0) d = -d; if ((uint32_t)d > m) m = (uint32_t)d; }
  return m;
}

static int load(const char *name, uint32_t **code, size_t *len) {
  char p[512]; snprintf(p, sizeof p, "%s/%s", DIR, name); FILE *f = fopen(p, "rb");
  if (!f) { printf("FAIL cannot open %s\n", p); return 1; }
  static uint32_t buf[4][16384]; static int used; if (used >= 4) { fclose(f); return 1; }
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

static int ahb_lock(Ahb *a, int write, unsigned char **p) {
  void *v = 0; int32_t px = -1, row = -1; int e = AHardwareBuffer_lockAndGetInfo(a->b, write ? AHB_CPU : AHARDWAREBUFFER_USAGE_CPU_READ_OFTEN, -1, 0, &v, &px, &row);
  if (e || !v) { printf("FAIL AHardwareBuffer lock %d\n", e); return 1; }
  if (row != (int32_t)(a->stride * a->bpp)) { printf("FAIL AHardwareBuffer rows: lock says %d bytes, stride says %u\n", row, a->stride * a->bpp); return 1; }
  *p = v; return 0;
}
static int ahb_unlock(Ahb *a) { int e = AHardwareBuffer_unlock(a->b, 0); if (e) printf("FAIL AHardwareBuffer unlock %d\n", e); return e != 0; }
// A buffer in rows (CPU use), every byte 0x5a.
static int ahb_new(Ahb *a, const char *who, uint32_t w, uint32_t h, VkFormat f) {
  a->bpp = f == VK_FORMAT_R16G16B16A16_SFLOAT ? 8 : 4; // 5: HAL_PIXEL_FORMAT_BGRA_8888, not named in the NDK (memq1: allocates)
  AHardwareBuffer_Desc c = {.width = w, .height = h, .layers = 1, .usage = AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE | AHARDWAREBUFFER_USAGE_GPU_COLOR_OUTPUT | AHB_CPU,
    .format = a->bpp == 8 ? AHARDWAREBUFFER_FORMAT_R16G16B16A16_FLOAT : f == VK_FORMAT_R8G8B8A8_UNORM ? AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM : 5};
  int e = AHardwareBuffer_allocate(&c, &a->b); if (e || !a->b) { printf("FAIL AHardwareBuffer_allocate %d\n", e); return 1; }
  AHardwareBuffer_describe(a->b, &c); a->stride = c.stride;
  printf("AHB %s width %u height %u format 0x%x usage 0x%llx stride %u bytes %u padded %u\n", who, w, h, c.format, (unsigned long long)c.usage, c.stride, c.stride * a->bpp, c.stride > w);
  if (WANTPAD != 9 && (c.stride > w) != (WANTPAD != 0)) { WRONGPAD = 1; printf("BAD %s stride %u for width %u: wantpad=%u\n", who, c.stride, w, WANTPAD); }
  unsigned char *p; if (ahb_lock(a, 1, &p)) return 1; memset(p, 0x5a, (size_t)c.stride * a->bpp * h); return ahb_unlock(a);
}
// The Vulkan image over it (as memq.c does it). sRGB: a BGRA8 image with a mutable format; the caller makes the sRGB view.
static int ahb_image(VkPhysicalDevice pd, VkDevice d, Ahb *a, const char *who, uint32_t w, uint32_t h, VkFormat f, VkImageUsageFlags use, VkImage *img, VkDeviceMemory *mem) {
  PFN_vkGetAndroidHardwareBufferPropertiesANDROID get = (PFN_vkGetAndroidHardwareBufferPropertiesANDROID)vkGetDeviceProcAddr(d, "vkGetAndroidHardwareBufferPropertiesANDROID");
  if (!get) { printf("FAIL no vkGetAndroidHardwareBufferPropertiesANDROID\n"); return 1; }
  const int srgb = is_srgb(f); const VkFormat base = srgb ? VK_FORMAT_B8G8R8A8_UNORM : f;
  VkAndroidHardwareBufferFormatPropertiesANDROID fp = {.sType = VK_STRUCTURE_TYPE_ANDROID_HARDWARE_BUFFER_FORMAT_PROPERTIES_ANDROID};
  VkAndroidHardwareBufferPropertiesANDROID p = {.sType = VK_STRUCTURE_TYPE_ANDROID_HARDWARE_BUFFER_PROPERTIES_ANDROID, .pNext = &fp}; CK(get(d, a->b, &p));
  printf("AHBVK %s format %d features 0x%x size 0x%llx memtypes 0x%x\n", who, fp.format, fp.formatFeatures, (unsigned long long)p.allocationSize, p.memoryTypeBits);
  if (fp.format != base) { printf("FAIL AHardwareBuffer has Vulkan format %d, wanted %d\n", fp.format, base); return 1; }
  VkFormatFeatureFlags need = (use & VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT ? VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT : 0) |
    (use & VK_IMAGE_USAGE_SAMPLED_BIT ? VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT | (MINF || MAGF ? VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT : 0) : 0);
  if ((fp.formatFeatures & need) != need) { printf("FAIL AHardwareBuffer format lacks features 0x%x\n", need & ~fp.formatFeatures); return 1; }
  const VkFormat views[2] = {VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_B8G8R8A8_SRGB};
  VkImageFormatListCreateInfo fl = {VK_STRUCTURE_TYPE_IMAGE_FORMAT_LIST_CREATE_INFO, .viewFormatCount = 2, .pViewFormats = views};
  VkExternalMemoryImageCreateInfo ex = {VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO, .pNext = srgb ? &fl : 0, .handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_ANDROID_HARDWARE_BUFFER_BIT_ANDROID};
  VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .pNext = &ex, .flags = srgb ? VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT : 0, .imageType = VK_IMAGE_TYPE_2D, .format = base,
    .extent = {w, h, 1}, .mipLevels = 1, .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = VK_IMAGE_TILING_OPTIMAL, .usage = use, .initialLayout = VK_IMAGE_LAYOUT_UNDEFINED};
  CK(vkCreateImage(d, &ii, 0, img));
  int mt = memtype(pd, p.memoryTypeBits, 0); if (mt < 0) { printf("FAIL no memory type for the AHardwareBuffer\n"); return 1; }
  VkMemoryDedicatedAllocateInfo de = {VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, .image = *img};
  VkImportAndroidHardwareBufferInfoANDROID im = {VK_STRUCTURE_TYPE_IMPORT_ANDROID_HARDWARE_BUFFER_INFO_ANDROID, .pNext = &de, .buffer = a->b};
  VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .pNext = &im, .allocationSize = p.allocationSize, .memoryTypeIndex = (uint32_t)mt};
  CK(vkAllocateMemory(d, &ma, 0, mem)); CK(vkBindImageMemory(d, *img, *mem, 0)); return 0;
}

// mipq=1: which images of several levels there are: tilings, exported memory, AHardwareBuffers. Nothing is made but the buffers, and they are given back.
static int mipquery(VkPhysicalDevice pd) {
  static const struct { VkFormat f; uint32_t ahb; const char *n; } F[3] = {{VK_FORMAT_B8G8R8A8_UNORM, 5, "bgra8"}, {VK_FORMAT_R8G8B8A8_UNORM, AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM, "rgba8"},
    {VK_FORMAT_R16G16B16A16_SFLOAT, AHARDWAREBUFFER_FORMAT_R16G16B16A16_FLOAT, "rgba16f"}};
  static const struct { VkExternalMemoryHandleTypeFlagBits t; const char *n; } X[4] = {{0, "none"}, {VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT, "opaque_fd"},
    {VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT, "dma_buf"}, {VK_EXTERNAL_MEMORY_HANDLE_TYPE_ANDROID_HARDWARE_BUFFER_BIT_ANDROID, "ahb"}};
  const VkImageUsageFlags U[2] = {VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT, VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT};
  for (int i = 0; i < 3; i++) for (int t = 0; t < 2; t++) for (int u = 0; u < 2; u++) for (int x = 0; x < 4; x++) {
    VkPhysicalDeviceExternalImageFormatInfo e = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO, .handleType = X[x].t};
    VkPhysicalDeviceImageFormatInfo2 q = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2, .pNext = x ? &e : 0, .format = F[i].f, .type = VK_IMAGE_TYPE_2D,
      .tiling = t ? VK_IMAGE_TILING_LINEAR : VK_IMAGE_TILING_OPTIMAL, .usage = U[u]};
    VkExternalImageFormatProperties ep = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_IMAGE_FORMAT_PROPERTIES};
    VkImageFormatProperties2 p = {.sType = VK_STRUCTURE_TYPE_IMAGE_FORMAT_PROPERTIES_2, .pNext = x ? &ep : 0};
    VkResult r = vkGetPhysicalDeviceImageFormatProperties2(pd, &q, &p);
    printf("MIPQ %s %s %s %s result %d levels %u features 0x%x\n", F[i].n, t ? "linear" : "optimal", u ? "target" : "sampled", X[x].n, r, r ? 0 : p.imageFormatProperties.maxMipLevels,
      r || !x ? 0 : ep.externalMemoryProperties.externalMemoryFeatures);
  }
  for (int i = 0; i < 3; i++) for (int m = 0; m < 2; m++) for (int c = 0; c < 2; c++) {
    AHardwareBuffer_Desc a = {.width = 512, .height = 224, .layers = 1, .format = F[i].ahb, .usage = AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE | AHARDWAREBUFFER_USAGE_GPU_COLOR_OUTPUT |
      (m ? AHARDWAREBUFFER_USAGE_GPU_MIPMAP_COMPLETE : 0) | (c ? AHB_CPU : 0)};
    AHardwareBuffer *b = 0; int e = AHardwareBuffer_allocate(&a, &b); if (!e && b) { AHardwareBuffer_describe(b, &a); AHardwareBuffer_release(b); }
    printf("MIPAHB %s levels %s cpu %d result %d stride %u\n", F[i].n, m ? "full" : "one", c, e, e ? 0 : a.stride);
  }
  printf("RESULT QUERY\n"); return 0;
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
    else if (!strcmp(o, "texfmt")) { if (!strcmp(e, "rgba8")) TFMT = 0; else if (!strcmp(e, "bgra8")) TFMT = 1; else if (!strcmp(e, "r8")) TFMT = 2; else if (!strcmp(e, "rgba16f")) TFMT = 3; else if (!strcmp(e, "astc")) TFMT = 4; else if (!strcmp(e, "a8")) TFMT = 5; else if (!strcmp(e, "rg8")) TFMT = 9; else if (!strcmp(e, "r32f")) TFMT = 10; else if (!strcmp(e, "bgra8srgb")) TFMT = 11; else { printf("bad texfmt\n"); return 2; } }
    else if (!strcmp(o, "textiling")) { if (!strcmp(e, "linear")) TLIN = 1; else if (!strcmp(e, "optimal")) TLIN = 0; else { printf("bad textiling\n"); return 2; } }
    else if (!strcmp(o, "texhost")) THOST = v; else if (!strcmp(o, "texmap")) TMAP = v; else if (!strcmp(o, "texhv")) TEXHV = v;
    else if (!strcmp(o, "texstorage")) TSTOR = v; else if (!strcmp(o, "texmutable")) TMUT = v; else if (!strcmp(o, "texnocomp")) TNOCOMP = v;
    else if (!strcmp(o, "filter")) { if (!strcmp(e, "nearest")) TFILT = 0; else if (!strcmp(e, "linear")) TFILT = 1; else { printf("bad filter\n"); return 2; } }
    else if (!strcmp(o, "addr")) TADDR = v;
    else if (!strcmp(o, "pattern")) { if (!strcmp(e, "solid")) TPAT = 0; else if (!strcmp(e, "grad")) TPAT = 1; else if (!strcmp(e, "idx")) TPAT = 2; else if (!strcmp(e, "code")) TPAT = 3; else if (!strcmp(e, "hash")) TPAT = 4; else if (!strcmp(e, "lvl")) TPAT = 5; else { printf("bad pattern\n"); return 2; } }
    else if (!strcmp(o, "texcol")) TCOL = v; else if (!strcmp(o, "expect")) EXPECT = v, HAVE_EXPECT = 1;
    else if (!strcmp(o, "check")) { if (!strcmp(e, "tex")) CHECKTEX = 1; else if (!strcmp(e, "samp")) CHECKTEX = 2; else if (!strcmp(e, "lvl")) CHECKTEX = 3; else { printf("bad check\n"); return 2; } }
    else if (!strcmp(o, "tol")) TOL = v; else if (!strcmp(o, "blend")) BLEND = v;
    else if (!strcmp(o, "scx")) SCX = v, HAVE_SC = 1; else if (!strcmp(o, "scy")) SCY = v, HAVE_SC = 1;
    else if (!strcmp(o, "scw")) SCW = v, HAVE_SC = 1; else if (!strcmp(o, "sch")) SCH = v, HAVE_SC = 1; else if (!strcmp(o, "dynsc")) DYNSC = v;
    else if (!strcmp(o, "pipes")) PIPES = v; else if (!strcmp(o, "draws")) DRAWS = v; else if (!strcmp(o, "pos2")) POS2 = v; else if (!strcmp(o, "colour2")) COLOUR2 = v;
    else if (!strcmp(o, "index")) INDEX = v; else if (!strcmp(o, "vcomp")) VCOMP = v; else if (!strcmp(o, "vstride")) VSTRIDE = v;
    else if (!strcmp(o, "voff")) VOFF = v; else if (!strcmp(o, "vloc")) VLOC = v; else if (!strcmp(o, "vattr2")) VATTR2 = v;
    else if (!strcmp(o, "vrate")) VRATE = v; else if (!strcmp(o, "pc3")) PC3 = v;
    else if (!strcmp(o, "minf") || !strcmp(o, "magf")) { uint32_t f = !strcmp(e, "linear") ? 1 : !strcmp(e, "nearest") ? 0 : 9; if (f == 9) { printf("bad filter\n"); return 2; } if (o[1] == 'i') MINF = f; else MAGF = f; }
    else if (!strcmp(o, "addru")) ADDRU = v; else if (!strcmp(o, "addrv")) ADDRV = v;
    else if (!strcmp(o, "border")) { if (!strcmp(e, "tb")) BORDER = VK_BORDER_COLOR_FLOAT_TRANSPARENT_BLACK; else if (!strcmp(e, "ob")) BORDER = VK_BORDER_COLOR_FLOAT_OPAQUE_BLACK; else if (!strcmp(e, "ow")) BORDER = VK_BORDER_COLOR_FLOAT_OPAQUE_WHITE; else { printf("bad border\n"); return 2; } }
    else if (!strcmp(o, "unnorm")) UNNORM = v; else if (!strcmp(o, "aniso")) ANISO = v;
    else if (!strcmp(o, "mipmode")) { if (!strcmp(e, "linear")) MIPMODE = 1; else if (!strcmp(e, "nearest")) MIPMODE = 0; else { printf("bad mipmode\n"); return 2; } }
    else if (!strcmp(o, "lodbias")) LODBIAS = strtof(e, 0); else if (!strcmp(o, "maxlod")) MAXLOD = strtof(e, 0);
    else if (!strcmp(o, "swz")) { if (strlen(e) != 4 || strspn(e, "rgba01") != 4) { printf("bad swz\n"); return 2; } memcpy(SWZ, e, 5); }
    else if (!strcmp(o, "tex2")) TEX2 = v; else if (!strcmp(o, "tex2w")) T2W = v; else if (!strcmp(o, "tex2h")) T2H = v; else if (!strcmp(o, "texcol2")) T2COL = v;
    else if (!strcmp(o, "uprow")) UPROW = v; else if (!strcmp(o, "wmask")) WMASK = v; else if (!strcmp(o, "natt")) NATT = v;
    else if (!strcmp(o, "attfmts")) { char *t = e; for (uint32_t k = 1; k < 4 && t && *t; k++) { const char *nm[8] = {"rgba8", "bgra8", "rgba16f", "r32f", "", "", "", "rg32f"}; size_t l = strcspn(t, ",");
        uint32_t f = 9; for (uint32_t j = 0; j < 8; j++) if (l && strlen(nm[j]) == l && !strncmp(t, nm[j], l)) f = j; if (f == 9) { printf("bad attfmts\n"); return 2; } AFMT[k] = f; t = t[l] ? t + l + 1 : 0; } }
    else if (!strcmp(o, "fmt0")) { if (!strcmp(e, "rgba16f")) FMT0 = 2; else if (!strcmp(e, "r32f")) FMT0 = 3; else if (!strcmp(e, "a2r10")) FMT0 = 4; else if (!strcmp(e, "a2b10")) FMT0 = 5; else if (!strcmp(e, "bgra8srgb")) FMT0 = 6; else { printf("bad fmt0\n"); return 2; } }
    else if (!strcmp(o, "attbl") || !strcmp(o, "attwm")) { char *t = e; int bl = o[3] == 'b'; for (int k = 0; k < 3; k++) { char *q; long x = strtol(t, &q, 0);
        if (q == t || x < 0 || x > (bl ? 7 : 15)) { printf("bad %s\n", o); return 2; } if (bl) ATTBL[k] = (int)x; else ATTWM[k] = (uint32_t)x; if (*q != ',') break; t = q + 1; }
      if (bl) HAVE_ATTBL = 1; }
    else if (!strcmp(o, "inattk2")) INATTK2 = v; else if (!strcmp(o, "nocheck")) NOCHECK = v;
    else if (!strcmp(o, "half")) HALF = v;
    else if (!strcmp(o, "ahb")) AHBT = v, nw = 0; else if (!strcmp(o, "wantpad")) WANTPAD = v, nw = 0; else if (!strcmp(o, "texahb")) TAHB = v; else if (!strcmp(o, "preload")) PRELOAD = v;
    else if (!strcmp(o, "expclr")) EXPCLR = v, HAVE_EXPCLR = 1; else if (!strcmp(o, "fmtq")) FMTQ = v; else if (!strcmp(o, "fmtchk")) FMTCHK = v;
    else if (!strcmp(o, "fcol")) { if (!fquad(e, FCOL)) { printf("bad fcol\n"); return 2; } HAVE_FCOL = 1; }
    else if (!strcmp(o, "fcol2")) { if (!fquad(e, FCOL2)) { printf("bad fcol2\n"); return 2; } HAVE_FCOL2 = 1; }
    else if (!strcmp(o, "fpre")) { if (!fquad(e, FPRE)) { printf("bad fpre\n"); return 2; } HAVE_FPRE = 1; }
    else if (!strcmp(o, "fclr")) { if (!fquad(e, FCLR)) { printf("bad fclr\n"); return 2; } HAVE_FCLR = 1; }
    else if (!strcmp(o, "trmask")) TRM = v; else if (!strcmp(o, "ldmask")) LDM = v; else if (!strcmp(o, "dcmask")) DCM = v; else if (!strcmp(o, "stmask")) STM = v;
    else if (!strcmp(o, "transient")) TRANSIENT = v; else if (!strcmp(o, "readatt")) READATT = v;
    else if (!strcmp(o, "inatt")) INATT = v; else if (!strcmp(o, "inattk")) INATTK = v; else if (!strcmp(o, "expect1")) EXPECT1 = v, HAVE_EXPECT1 = 1;
    else if (!strcmp(o, "dyn")) DYN = v; else if (!strcmp(o, "zclr")) ZCLR = v; else if (!strcmp(o, "tlevels")) TLEVELS = v; else if (!strcmp(o, "tlevel")) TLEVEL = v;
    else if (!strcmp(o, "ds8")) DS8 = v; else if (!strcmp(o, "dsclr")) DSCLR = v; else if (!strcmp(o, "sten")) STEN = v; else if (!strcmp(o, "sref")) SREF = v;
    else if (!strcmp(o, "levels")) LEVELS = v; else if (!strcmp(o, "baselv")) BASELV = v; else if (!strcmp(o, "viewlv")) VIEWLV = v;
    else if (!strcmp(o, "texexport")) TEXEXP = v; else if (!strcmp(o, "ahbmip")) AHBMIP = v; else if (!strcmp(o, "mipq")) MIPQ = v; else if (!strcmp(o, "texdump")) TEXDUMP = e;
    else { printf("unknown option %s\n", argv[i]); return 2; }
    NEWOPT |= nw;
  }
  if (POS > 3 || W < 1 || W > 4096 || H < 1 || H > 4096 || TRIS < 1 || TRIS > 1000 || STORAGE > 1 || MUTABLE > 1 || HOST > 1) { printf("bad option value\n"); return 2; }
  if ((HALF && (READATT ? NATT < 2 || AFMT[READATT] != 2 || DRAWS != 1 : FMT0 != 2 || (NATT != 1 && !DYN))) || (HALF && ( NOCHECK || DRAWS > 2 || VRATE || CHECKTEX))) { printf("half=1 needs fmt0=rgba16f natt=1, no nocheck/tex/vrate, at most 2 draws\n"); return 2; }
  if (HAVE_ATTBL && (NATT < 2 || BLEND || PIPES > 1)) { printf("attbl needs natt>=2, no blend=/pipes=\n"); return 2; }
  if (HAVE_FPRE && (!HALF || !(LDM & 1) || (NATT != 1 && !DYN) || CLEARONLY || DEPTH)) { printf("fpre needs half=1 ldmask=1 natt=1, no clear=1\n"); return 2; }
  if (HOST && !LINEAR) { printf("host=1 needs tiling=linear\n"); return 2; }
  if (!HAVE_SC) { SCW = W; SCH = H; } else { if (!SCW) SCW = W - SCX; if (!SCH) SCH = H - SCY; }
  if (!VSTRIDE) VSTRIDE = VATTR2 == 1 ? (VOFF + 16 > 4 * VCOMP ? VOFF + 16 : 4 * VCOMP) : VOFF + 4 * VCOMP;
  if (TEX > 1 || TW < 1 || TW > 4096 || TH < 1 || TH > 4096 || THOST > 1 || TMAP > 1 || TADDR > 3 || (CHECKTEX && !TEX) || DYNSC > 1 ||
      SCX + SCW > W || SCY + SCH > H || DRAWS < 1 || DRAWS > 64 || (DRAWS > 2 && !NOCHECK) || PIPES < 1 || PIPES > 3 || (PIPES > 1 && (BLEND || DRAWS < PIPES)) || POS2 > 3 || (INDEX && INDEX != 16 && INDEX != 32) || VCOMP < 2 || VCOMP > 4 ||
      VSTRIDE < VOFF + 4 * VCOMP || VSTRIDE > 256 || VLOC > 14 || VATTR2 > 2 || VRATE > 1 || PC3 > 1) { printf("bad option value\n"); return 2; }
  if (MINF == 9) MINF = TFILT; if (MAGF == 9) MAGF = TFILT; if (ADDRU == 9) ADDRU = TADDR; if (ADDRV == 9) ADDRV = TADDR;
  if (TFMT == 5 && !SWZ[0]) memcpy(SWZ, "000r", 5);
  if (ADDRU > 3 || ADDRV > 3 || UNNORM > 1 || ANISO < 1 || ANISO > 16 || TEX2 > 2 || (TEX2 && !TEX) || T2W < 1 || T2W > 4096 || T2H < 1 || T2H > 4096 ||
      (UPROW && (UPROW < TW || TFMT == 4 || THOST)) || WMASK > 15 || NATT < 1 || NATT > 3 || TRANSIENT > 1 || READATT >= NATT || INATT > 1 || INATTK >= NATT ||
      (TRANSIENT && TRM) || (FMT0 != 9 && BGRA) || ((TRM | LDM | DCM | STM) >> NATT) || (LDM & DCM) || (!NOCHECK && ((TRM | STM) >> READATT & 1)) || (INATTK2 != 9 && (!INATT || INATTK2 >= NATT || INATTK2 == INATTK)) || (TFMT == 4 && (TLIN || (TW & 3) || (TH & 3))) || (!NOCHECK && !HALF && AFMT[READATT] == 2) || (INATT && DEPTH)) { printf("bad option value (batch 6)\n"); return 2; }
  if (FMTQ > 1 || FMTCHK > 1 || (HAVE_EXPCLR && BGRA) || (FMT0 >= 4 && FMT0 != 9 && (!HAVE_EXPECT || !HAVE_EXPCLR || (DRAWS == 2 && !HAVE_EXPECT1) || CHECKTEX || HALF || NOCHECK || READATT))) {
    printf("fmt0=a2r10/a2b10 need expect= expclr= (expect1= with draws=2), no check=tex/half/nocheck/readatt; fmtq/fmtchk 0 or 1\n"); return 2; }
  if (TRANSIENT) TRM = ((1u << NATT) - 1) & ~1u;
  if (FMT0 != 9) AFMT[0] = FMT0;
  if (!NOCHECK && !HALF && AFMT[READATT] == 2) { printf("bad option value (batch 10: readatt format)\n"); return 2; }
  if (UNNORM && (MINF != MAGF || MIPMODE || ADDRU < 2 || ADDRV < 2 || ANISO > 1 || MAXLOD != 0)) { printf("unnorm=1 needs minf=magf, mipmode nearest, clamp modes, aniso 1, maxlod 0\n"); return 2; }
  if (AHBT > 1 || TAHB > 1 || PRELOAD > 1 || (WANTPAD != 9 && (WANTPAD > 1 || !(AHBT || TAHB))) || (AHBT && (LINEAR || HOST || STORAGE || MUTABLE || DEPTH || INATT || READATT || (FMT0 != 9 && FMT0 != 2 && FMT0 != 6))) ||
      (TAHB && (!TEX || TLIN || THOST || TEXHV || TSTOR || TMUT || UPROW || (TFMT > 1 && TFMT != 3 && TFMT != 11))) || ((AHBT || TAHB) && TNOCOMP) ||
      (PRELOAD && (!(LDM & 1) || !(AHBT || HOST) || (HALF ? FMT0 != 2 || !HAVE_FPRE || !DYN : FMT0 != 9 || HAVE_FPRE) || TEX || CLEARONLY))) { printf("bad ahb/texahb/wantpad/preload combination\n"); return 2; }
  if (CHECKTEX == 2 && (BGRA || FMT0 != 9 || READATT || DRAWS != 1 || BLEND || HAVE_EXPECT || SWZ[0] || ADDRU != 2 || ADDRV != 2 || MINF != MAGF || (TFMT != 0 && TFMT != 1 && TFMT != 3 && TFMT != 9 && TFMT != 10 && TFMT != 11))) {
    printf("check=samp needs an rgba8 target, one draw, addr=2, minf=magf, texfmt rgba8/bgra8/rgba16f/r32f/bgra8srgb\n"); return 2; }
  if ((TFMT == 10 || TFMT == 11) && CHECKTEX != 2) { printf("texfmt=r32f/bgra8srgb needs check=samp\n"); return 2; }
  if (BLEND > 7 || (READATT && CHECKTEX)) { printf("bad option value\n"); return 2; }
  if (AHBMIP) { uint32_t m = TW > TH ? TW : TH; LEVELS = 1; while (m >>= 1) LEVELS++; }
  if (!VIEWLV) VIEWLV = LEVELS - (BASELV < LEVELS ? BASELV : 0);
  if (DYN > 6 || ZCLR > 1 || DS8 > 1 || DSCLR > 1 || STEN > 1 || MIPQ > 1 || TEXEXP > 1 || AHBMIP > 2 || (ZCLR && !DYN) || (DYN && (INATT || CLEARONLY || STORAGE || MUTABLE || DEPTH)) ||
      (DS8 && !DYN) || ((DSCLR || STEN) && !DS8) || (STEN && !DSCLR) || SREF < 1 || SREF > 255 ||
      TLEVELS < 1 || TLEVELS > 13 || TLEVEL >= TLEVELS || (TLEVELS > 1 && (!DYN || LINEAR || AHBT || PRELOAD || FMT0 != 9 || W << TLEVEL > 4096 || H << TLEVEL > 4096)) ||
      LEVELS < 1 || LEVELS > 13 || BASELV + VIEWLV > LEVELS || (LEVELS > 1) != (TPAT == 5) || (TPAT == 5) != (CHECKTEX == 3) ||
      (LEVELS > 1 && (THOST || TEX2 || TAHB || UPROW || TFMT > 1 || BGRA || FMT0 != 9 || READATT || DRAWS != 1 || BLEND || HAVE_EXPECT || SWZ[0] || TW > 1024 || TH > 1024)) ||
      ((TEXEXP || AHBMIP || TEXDUMP) && (!TEX || TAHB)) || (AHBMIP && (TEXEXP || TLIN || TNOCOMP || TEXHV))) { printf("bad option value (batch capui)\n"); return 2; }
  if (THOST && !TLIN) { printf("texhost=1 needs textiling=linear\n"); return 2; }
  if (TEXHV > 1 || (TEXHV && (!TEX || TLIN || THOST || !TMAP))) { printf("texhv=1 needs tex=1 textiling=optimal texhost=0 texmap=1\n"); return 2; }
  if (TSTOR > 1 || TMUT > 1 || TNOCOMP > 1 || ((TSTOR || TMUT || TNOCOMP) && (!TEX || TLIN || THOST))) { printf("texstorage/texmutable/texnocomp need tex=1 textiling=optimal texhost=0\n"); return 2; }
  if ((VCOMP != 2 || VOFF || VLOC || VATTR2 || VRATE || VSTRIDE != 8) && !VB) { printf("vertex layout options need vb=1\n"); return 2; }
  if (VATTR2 == 1 && VSTRIDE < VOFF + 16) { printf("vattr2=1 needs vstride >= voff+16\n"); return 2; }
  if (VRATE && (TRIS != 1 || DRAWS != 1 || INDEX)) { printf("vrate=1 needs tris=1 draws=1 index=0\n"); return 2; }
  if (PC3 && (VB || TRIS != 1 || DRAWS != 1)) { printf("pc3=1 needs vb=0 tris=1 draws=1\n"); return 2; }
  if (CLEARONLY && NEWOPT && !HALF) { printf("clear=1 takes no batch-4 option\n"); return 2; }
  // Expected words in memory: `colour` and the clear colour are R,G,B,A bytes; BGRA stores B,G,R,A.
  const uint32_t want_colour = BGRA ? swaprb(COLOUR) : COLOUR, want_clear = BGRA ? swaprb(CLEAR_WORD) : CLEAR_WORD;
  if (W == H) printf("CONFIG colour=0x%08x pos=%u size=%u tris=%u vb=%u depth=%u clear=%u", COLOUR, POS, W, TRIS, VB, DEPTH, CLEARONLY);
  else printf("CONFIG colour=0x%08x pos=%u width=%u height=%u tris=%u vb=%u depth=%u clear=%u", COLOUR, POS, W, H, TRIS, VB, DEPTH, CLEARONLY);
  if (LINEAR || BGRA || STORAGE || MUTABLE || HOST) printf(" tiling=%s format=%s storage=%u mutable=%u host=%u", LINEAR ? "linear" : "optimal", BGRA ? "bgra8" : "rgba8", STORAGE, MUTABLE, HOST);
  printf("\n");
  if (AHBT || TAHB || PRELOAD) printf("CONFIGSHARE ahb=%u texahb=%u wantpad=%u preload=%u\n", AHBT, TAHB, WANTPAD, PRELOAD);
  if (NEWOPT) {
    printf("CONFIG4 tex=%u texw=%u texh=%u texfmt=%u textiling=%u texhost=%u texmap=%u filter=%u addr=%u pattern=%u texcol=0x%08x", TEX, TW, TH, TFMT, TLIN, THOST, TMAP, TFILT, TADDR, TPAT, TCOL);
    printf(" expect=%s0x%08x check=%u tol=%u blend=%u scissor=%u,%u,%u,%u dynsc=%u draws=%u pos2=%u colour2=0x%08x index=%u", HAVE_EXPECT ? "" : "(none)", EXPECT, CHECKTEX, TOL, BLEND, SCX, SCY, SCW, SCH, DYNSC, DRAWS, POS2, COLOUR2, INDEX);
    printf(" vcomp=%u vstride=%u voff=%u vloc=%u vattr2=%u vrate=%u pc3=%u\n", VCOMP, VSTRIDE, VOFF, VLOC, VATTR2, VRATE, PC3);
    printf("CONFIG6 swz=%s minf=%u magf=%u addru=%u addrv=%u border=%u unnorm=%u mipmode=%u lodbias=%g maxlod=%g aniso=%u tex2=%u tex2=%ux%u texcol2=0x%08x uprow=%u wmask=0x%x natt=%u attfmts=%u,%u transient=%u readatt=%u inatt=%u inattk=%u expect1=%s0x%08x\n",
      SWZ[0] ? SWZ : "rgba", MINF, MAGF, ADDRU, ADDRV, BORDER, UNNORM, MIPMODE, LODBIAS, MAXLOD, ANISO, TEX2, T2W, T2H, T2COL, UPROW, WMASK, NATT, AFMT[1], AFMT[2], TRANSIENT, READATT, INATT, INATTK, HAVE_EXPECT1 ? "" : "(none)", EXPECT1);
    if (HALF || HAVE_FCOL || HAVE_FCOL2 || HAVE_FCLR) printf("CONFIG19 half=%u fcol=%g,%g,%g,%g fcol2=%g,%g,%g,%g fclr=%g,%g,%g,%g fpre=%u\n", HALF, FCOL[0], FCOL[1], FCOL[2], FCOL[3],
      FCOL2[0], FCOL2[1], FCOL2[2], FCOL2[3], FCLR[0], FCLR[1], FCLR[2], FCLR[3], HAVE_FPRE);
    printf("CONFIG10 fmt0=%u trmask=0x%x ldmask=0x%x dcmask=0x%x stmask=0x%x afmt=%u,%u,%u inattk2=%u nocheck=%u\n", FMT0, TRM, LDM, DCM, STM, AFMT[0], AFMT[1], AFMT[2], INATTK2, NOCHECK);
  }

  if (DYN || LEVELS > 1 || TEXEXP || MIPQ) printf("CONFIGUI dyn=%u zclr=%u tlevels=%u tlevel=%u ds8=%u dsclr=%u sten=%u sref=%u levels=%u baselv=%u viewlv=%u texexport=%u ahbmip=%u mipq=%u\n",
    DYN, ZCLR, TLEVELS, TLEVEL, DS8, DSCLR, STEN, SREF, LEVELS, BASELV, VIEWLV, TEXEXP, AHBMIP, MIPQ);
  DEPTH |= DS8; // one more attachment, behind the colours

  VkApplicationInfo ai = {VK_STRUCTURE_TYPE_APPLICATION_INFO, .apiVersion = DYN ? VK_API_VERSION_1_3 : VK_API_VERSION_1_1};
  VkInstanceCreateInfo ic = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &ai};
  if (getenv("CAPTRI_PARSE_ONLY")) { printf("PARSE OK\n"); return 0; } // Mac check of the option rules (no Vulkan call before this)
  VkInstance in; CK(vkCreateInstance(&ic, 0, &in)); uint32_t n = 1; VkPhysicalDevice pd; vkEnumeratePhysicalDevices(in, &n, &pd);
  if (MIPQ) return mipquery(pd);
  if (FMTQ) { // capfmt: format properties as the vendor driver reports them
    const VkFormat qf[4] = {VK_FORMAT_A2R10G10B10_UNORM_PACK32, VK_FORMAT_A2B10G10R10_UNORM_PACK32, VK_FORMAT_R32_SFLOAT, VK_FORMAT_R8G8B8A8_UNORM};
    const char *qn[4] = {"A2R10G10B10_UNORM_PACK32", "A2B10G10R10_UNORM_PACK32", "R32_SFLOAT", "R8G8B8A8_UNORM"};
    for (int i = 0; i < 4; i++) { VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(pd, qf[i], &fp);
      printf("FORMATQ %s (%d) optimal 0x%08x linear 0x%08x buffer 0x%08x colour_attachment %u blend %u\n", qn[i], qf[i], fp.optimalTilingFeatures, fp.linearTilingFeatures,
        fp.bufferFeatures, !!(fp.optimalTilingFeatures & VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT), !!(fp.optimalTilingFeatures & VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT)); }
    printf("RESULT QUERY\n"); return 0;
  }
  if (FMTCHK) { VkFormat f0 = FMT0 != 9 ? afmt(FMT0) : BGRA ? VK_FORMAT_B8G8R8A8_UNORM : VK_FORMAT_R8G8B8A8_UNORM; VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(pd, f0, &fp);
    VkFormatFeatureFlags need = VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT | (BLEND ? VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT : 0);
    printf("FORMATQ colour0 (%d) optimal 0x%08x needed 0x%x\n", f0, fp.optimalTilingFeatures, need);
    if ((fp.optimalTilingFeatures & need) != need) { printf("RESULT SKIP colour 0 format lacks features 0x%x\n", need & ~fp.optimalTilingFeatures); return 0; }
  }
  float pr = 1; VkDeviceQueueCreateInfo qc = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueCount = 1, .pQueuePriorities = &pr};
  VkDeviceCreateInfo dc = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qc};
  VkPhysicalDeviceFeatures feat; memset(&feat, 0, sizeof feat);
  if (TFMT == 4 || ANISO > 1) { // batch 6 only
    VkPhysicalDeviceFeatures have; vkGetPhysicalDeviceFeatures(pd, &have);
    if (TFMT == 4 && !have.textureCompressionASTC_LDR) { printf("FAIL no textureCompressionASTC_LDR\n"); return 1; }
    if (ANISO > 1 && !have.samplerAnisotropy) { printf("FAIL no samplerAnisotropy\n"); return 1; }
    feat.textureCompressionASTC_LDR = TFMT == 4; feat.samplerAnisotropy = ANISO > 1; dc.pEnabledFeatures = &feat;
  }
  VkPhysicalDeviceImageCompressionControlFeaturesEXT icf = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_COMPRESSION_CONTROL_FEATURES_EXT, .pNext = 0};
  const char *icext = VK_EXT_IMAGE_COMPRESSION_CONTROL_EXTENSION_NAME;
  const char *exts[12]; uint32_t nx = 0;
  if (TNOCOMP || TLEVELS > 1) {
    uint32_t ne = 0; vkEnumerateDeviceExtensionProperties(pd, 0, &ne, 0); VkExtensionProperties ep[512]; if (ne > 512) ne = 512;
    vkEnumerateDeviceExtensionProperties(pd, 0, &ne, ep); int has = 0; for (uint32_t i = 0; i < ne; i++) if (!strcmp(ep[i].extensionName, icext)) has = 1;
    printf("IMGCOMPEXT %u\n", has); if (!has) { printf("RESULT SKIP no %s\n", icext); return 0; }
    VkPhysicalDeviceFeatures2 f2 = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = &icf}; vkGetPhysicalDeviceFeatures2(pd, &f2);
    icf.pNext = 0; printf("IMGCOMPFEAT %u\n", icf.imageCompressionControl); if (!icf.imageCompressionControl) { printf("RESULT SKIP imageCompressionControl feature 0\n"); return 0; }
    exts[nx++] = icext; icf.pNext = (void *)dc.pNext; dc.pNext = &icf;
  }
  if (AHBT || TAHB || AHBMIP) {
    static const char *want[2] = {VK_ANDROID_EXTERNAL_MEMORY_ANDROID_HARDWARE_BUFFER_EXTENSION_NAME, VK_EXT_QUEUE_FAMILY_FOREIGN_EXTENSION_NAME};
    uint32_t ne = 0; vkEnumerateDeviceExtensionProperties(pd, 0, &ne, 0); VkExtensionProperties ep[512]; if (ne > 512) ne = 512;
    vkEnumerateDeviceExtensionProperties(pd, 0, &ne, ep); int has = 0; for (uint32_t i = 0; i < ne; i++) for (int k = 0; k < 2; k++) if (!strcmp(ep[i].extensionName, want[k])) has |= 1 << k;
    if (has != 3) { printf("RESULT SKIP no AHardwareBuffer extension (0x%x)\n", has); return 0; }
    exts[nx++] = want[0]; exts[nx++] = want[1];
  }
  VkPhysicalDeviceDynamicRenderingFeatures fdr = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES, .dynamicRendering = VK_TRUE};
  VkPhysicalDeviceAttachmentFeedbackLoopLayoutFeaturesEXT ffl = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ATTACHMENT_FEEDBACK_LOOP_LAYOUT_FEATURES_EXT, .attachmentFeedbackLoopLayout = VK_TRUE};
  VkPhysicalDeviceAttachmentFeedbackLoopDynamicStateFeaturesEXT ffd = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ATTACHMENT_FEEDBACK_LOOP_DYNAMIC_STATE_FEATURES_EXT, .attachmentFeedbackLoopDynamicState = VK_TRUE};
  // VK_KHR_dynamic_rendering_local_read is newer than the NDK's header: its feature structure, from the registry
  struct { VkStructureType sType; void *pNext; VkBool32 localRead; } flr = {(VkStructureType)1000232000, 0, VK_TRUE};
  struct { VkStructureType sType; void *pNext; VkBool32 layouts, video; } ful = {(VkStructureType)1000527000, 0, 0, 0}; // VK_KHR_unified_image_layouts, as above
  VkPhysicalDeviceShaderTileImageFeaturesEXT fti = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_TILE_IMAGE_FEATURES_EXT, .shaderTileImageColorReadAccess = VK_TRUE};
  VkPhysicalDeviceGraphicsPipelineLibraryFeaturesEXT fgl = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_GRAPHICS_PIPELINE_LIBRARY_FEATURES_EXT, .graphicsPipelineLibrary = VK_TRUE};
#define CHAIN(x) do { (x).pNext = (void *)dc.pNext; dc.pNext = &(x); } while (0)
  if (DYN) {
    static const struct { uint32_t from; const char *n; } X[6] = {{2, VK_EXT_ATTACHMENT_FEEDBACK_LOOP_LAYOUT_EXTENSION_NAME}, {2, VK_EXT_ATTACHMENT_FEEDBACK_LOOP_DYNAMIC_STATE_EXTENSION_NAME},
      {2, "VK_KHR_dynamic_rendering_local_read"}, {3, VK_EXT_SHADER_TILE_IMAGE_EXTENSION_NAME}, {4, VK_KHR_PIPELINE_LIBRARY_EXTENSION_NAME}, {4, VK_EXT_GRAPHICS_PIPELINE_LIBRARY_EXTENSION_NAME}};
    for (int k = 0; k < 6; k++) if (DYN >= X[k].from) { if (!hasext(pd, X[k].n)) { printf("RESULT SKIP no %s\n", X[k].n); return 0; } exts[nx++] = X[k].n; }
    if (DYN >= 6 && hasext(pd, "VK_KHR_unified_image_layouts")) { exts[nx++] = "VK_KHR_unified_image_layouts"; ful.layouts = 1; }
    const void *had = dc.pNext; dc.pNext = 0;
    CHAIN(fdr); if (DYN >= 2) { CHAIN(ffl); CHAIN(ffd); CHAIN(flr); } if (DYN >= 3) CHAIN(fti); if (DYN >= 4) CHAIN(fgl); if (ful.layouts) CHAIN(ful);
    // only what the device reports is asked for; the structures then hold the answers
    VkPhysicalDeviceFeatures2 fq = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, .pNext = (void *)dc.pNext}; vkGetPhysicalDeviceFeatures2(pd, &fq);
    fti.shaderTileImageDepthReadAccess = fti.shaderTileImageStencilReadAccess = VK_FALSE; fdr.pNext = (void *)had; ful.video = 0;
    if (DYN >= 6) printf("DYNFEAT unified layouts %u\n", ful.layouts);
    printf("DYNFEAT rendering %u loop %u %u %u tile %u library %u (of dyn=%u)\n", fdr.dynamicRendering, DYN >= 2 ? ffl.attachmentFeedbackLoopLayout : 0, DYN >= 2 ? ffd.attachmentFeedbackLoopDynamicState : 0,
      DYN >= 2 ? flr.localRead : 0, DYN >= 3 ? fti.shaderTileImageColorReadAccess : 0, DYN >= 4 ? fgl.graphicsPipelineLibrary : 0, DYN);
    if (!fdr.dynamicRendering || (DYN >= 2 && !(ffl.attachmentFeedbackLoopLayout && ffd.attachmentFeedbackLoopDynamicState)) || (DYN >= 4 && !fgl.graphicsPipelineLibrary)) { printf("RESULT SKIP a feature is not there\n"); return 0; }
  }
  if (TEXEXP) { if (!hasext(pd, VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME)) { printf("RESULT SKIP no %s\n", VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME); return 0; } exts[nx++] = VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME; }
  if (nx) { dc.enabledExtensionCount = nx; dc.ppEnabledExtensionNames = exts; }
  VkDevice d; CK(vkCreateDevice(pd, &dc, 0, &d)); VkQueue q; vkGetDeviceQueue(d, 0, 0, &q);
#define FN(n) PFN_##n n##_ = (PFN_##n)vkGetDeviceProcAddr(d, #n); if (DYN && !n##_) { printf("FAIL no " #n "\n"); return 1; }
  FN(vkCmdBeginRendering) FN(vkCmdEndRendering)

  // Colour target (and depth): device-local images.
  VkFormat cf = FMT0 != 9 ? afmt(FMT0) : BGRA ? VK_FORMAT_B8G8R8A8_UNORM : VK_FORMAT_R8G8B8A8_UNORM, df = VK_FORMAT_UNDEFINED;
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
    VkFormat cand[2] = {DS8 ? VK_FORMAT_D32_SFLOAT_S8_UINT : VK_FORMAT_D16_UNORM, DS8 ? VK_FORMAT_D32_SFLOAT_S8_UINT : VK_FORMAT_D32_SFLOAT};
    for (int i = 0; i < 2 && df == VK_FORMAT_UNDEFINED; i++) { VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(pd, cand[i], &fp);
      if (fp.optimalTilingFeatures & VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT) df = cand[i]; }
    if (df == VK_FORMAT_UNDEFINED) { printf("FAIL no depth format\n"); return 1; }
    printf("DEPTH format %d\n", df);
  }
  VkImage img[4]; VkImageView view[4]; VkDeviceMemory imem[4]; VkDeviceSize lin_offset = 0, lin_pitch = 0; Ahb tgt = {0, 0, 0}; unsigned char *lin_map = 0, *tmapp = 0; VkDeviceSize tmapn = 0;
  for (uint32_t i = 0; i < NATT + DEPTH; i++) {
    const int isd = i == NATT; const VkFormat fi = isd ? df : i ? afmt(AFMT[i]) : cf; // i: 0 main colour, 1..NATT-1 extra colour, NATT depth
    if (!i && AHBT) {
      if (ahb_new(&tgt, "target", W, H, cf) || ahb_image(pd, d, &tgt, "target", W, H, cf, VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT, &img[0], &imem[0])) return 1;
      VkImageViewCreateInfo v0 = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = img[0], .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = cf, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
      CK(vkCreateImageView(d, &v0, 0, &view[0])); continue;
    }
    VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .flags = !i && MUTABLE ? VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT : 0,
      .imageType = VK_IMAGE_TYPE_2D, .format = fi,
      .extent = {i ? W : W << TLEVEL, i ? H : H << TLEVEL, 1}, .mipLevels = i ? 1 : TLEVELS, .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT,
      .tiling = !i && LINEAR ? VK_IMAGE_TILING_LINEAR : VK_IMAGE_TILING_OPTIMAL,
      .usage = isd ? VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT
                 : TRM >> i & 1 ? (VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSIENT_ATTACHMENT_BIT | (INATT && (i == INATTK || i == INATTK2) ? VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT : 0))
                 : (VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT | (STORAGE ? VK_IMAGE_USAGE_STORAGE_BIT : 0) |
                    (INATT && (i == INATTK || i == INATTK2) ? VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT : 0)),
      .initialLayout = !i && PRELOAD ? VK_IMAGE_LAYOUT_PREINITIALIZED : VK_IMAGE_LAYOUT_UNDEFINED};
    if (DYN >= 2 && !isd && !(!i && LINEAR)) ii.usage |= VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_ATTACHMENT_FEEDBACK_LOOP_BIT_EXT; // the runtime's, for reads of its own pass
    VkImageCompressionControlEXT tcc = {VK_STRUCTURE_TYPE_IMAGE_COMPRESSION_CONTROL_EXT, .flags = VK_IMAGE_COMPRESSION_DISABLED_EXT};
    if (!i && TLEVELS > 1) ii.pNext = &tcc;
    CK(vkCreateImage(d, &ii, 0, &img[i])); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, img[i], &mr);
    VkMemoryPropertyFlags want = !i && HOST ? VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT : VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT;
    int mt = !isd && (TRM >> i & 1) ? memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_LAZILY_ALLOCATED_BIT) : -1;
    if (!isd && (TRM >> i & 1)) printf("TRANSIENT attachment %u lazily allocated memory type %d\n", i, mt);
    if (!i && TLEVELS > 1) mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT | VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT);
    if (mt < 0) mt = memtype(pd, mr.memoryTypeBits, want);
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
    if (!i && TLEVELS > 1 && (memflags(pd, mt) & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT)) { void *v; CK(vkMapMemory(d, imem[0], 0, VK_WHOLE_SIZE, 0, &v)); tmapp = v; tmapn = mr.size; memset(v, 0x5a, mr.size);
      VkMappedMemoryRange mm = {VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE, .memory = imem[0], .size = VK_WHOLE_SIZE}; CK(vkFlushMappedMemoryRanges(d, 1, &mm)); printf("TARGETMAP mapped\n"); }
    VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = img[i], .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = fi,
      .subresourceRange = {isd ? (DS8 ? VK_IMAGE_ASPECT_DEPTH_BIT | VK_IMAGE_ASPECT_STENCIL_BIT : VK_IMAGE_ASPECT_DEPTH_BIT) : VK_IMAGE_ASPECT_COLOR_BIT, i ? 0 : TLEVEL, 1, 0, 1}};
    CK(vkCreateImageView(d, &vi, 0, &view[i]));
  }
  if (PRELOAD) { // the known contents colour 0 is loaded from: pattern code, in the target's byte order
    unsigned char *p; VkDeviceSize row = AHBT ? (VkDeviceSize)tgt.stride * tgt.bpp : lin_pitch;
    if (AHBT) { if (ahb_lock(&tgt, 1, &p)) return 1; } else { void *v; CK(vkMapMemory(d, imem[0], 0, VK_WHOLE_SIZE, 0, &v)); lin_map = v; p = lin_map + lin_offset; }
    uint16_t hw_[4]; for (int c = 0; c < 4; c++) hw_[c] = f2h(FPRE[c]);
    for (uint32_t y = 0; y < H; y++) for (uint32_t x = 0; x < W; x++) if (HALF) memcpy(p + y * row + 8 * x, hw_, 8); else { uint32_t t = codeword(x, y); if (BGRA) t = swaprb(t); memcpy(p + y * row + 4 * x, &t, 4); }
    if (AHBT && ahb_unlock(&tgt)) return 1;
  }

  // tex=1: the sampled image(s), sampler(s) and descriptor set. Filled later by their own submit. inatt=1 adds binding 2.
  VkFormat tf = TFMT == 5 || TFMT == 2 ? VK_FORMAT_R8_UNORM : TFMT == 1 ? VK_FORMAT_B8G8R8A8_UNORM : TFMT == 3 ? VK_FORMAT_R16G16B16A16_SFLOAT
              : TFMT == 10 ? VK_FORMAT_R32_SFLOAT : TFMT == 11 ? VK_FORMAT_B8G8R8A8_SRGB : TFMT == 4 ? VK_FORMAT_ASTC_4x4_UNORM_BLOCK : TFMT == 9 ? VK_FORMAT_R8G8_UNORM : VK_FORMAT_R8G8B8A8_UNORM;
  uint32_t tbpp = TFMT == 2 || TFMT == 5 ? 1 : TFMT == 3 ? 8 : TFMT == 9 ? 2 : 4;
  unsigned char *texp = 0; VkDeviceSize texn = 0; VkDeviceMemory texm = 0; VkDeviceSize lvoff[16] = {0}; Ahb mipb = {0, 0, 0};
  VkImage timg[2] = {0, 0}; VkDeviceMemory tmem[2] = {0, 0}; VkImageView tview[2] = {0, 0}; VkSampler tsamp[2] = {0, 0}; VkDescriptorSetLayout dsl = 0; VkDescriptorSet dset = 0;
  VkBuffer tstage[2] = {0, 0}; VkDeviceMemory tsmem[2]; void *tsp = 0; uint32_t tupw[2] = {TW, T2W}, tuph[2] = {TH, T2H}, tuprow = 0;
  for (uint32_t k = 0; k < (TEX ? 1 + (TEX2 ? 1 : 0) : 0); k++) {
    // k = 1: the second texture, always RGBA8 optimal, solid texcol2, filled through a staging buffer
    const VkFormat f = k ? VK_FORMAT_R8G8B8A8_UNORM : tf; const uint32_t bpp = k ? 4 : tbpp, lin = k ? 0 : TLIN, host = k ? 0 : THOST, w = tupw[k], h = tuph[k];
    if (!k && TAHB) {
      Ahb a; unsigned char *p; if (ahb_new(&a, "texture", w, h, f) || ahb_lock(&a, 1, &p)) return 1;
      for (uint32_t y = 0; y < h; y++) for (uint32_t x = 0; x < w; x++) {
        uint32_t t = texel(x, y); unsigned char *o = p + ((size_t)y * a.stride + x) * bpp;
        if (TFMT == 3) for (int c = 0; c < 4; c++) { uint16_t v = half((float)(t >> 8 * c & 255) / 255.0f); memcpy(o + 2 * c, &v, 2); }
        else { if (TFMT) t = swaprb(t); memcpy(o, &t, 4); }
      }
      if (ahb_unlock(&a) || ahb_image(pd, d, &a, "texture", w, h, f, VK_IMAGE_USAGE_SAMPLED_BIT, &timg[0], &tmem[0])) return 1;
      goto view;
    }
    VkFormatProperties fp; vkGetPhysicalDeviceFormatProperties(pd, f, &fp);
    VkFormatFeatureFlags have = lin ? fp.linearTilingFeatures : fp.optimalTilingFeatures;
    VkFormatFeatureFlags need = VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT | (!k && (MINF || MAGF) ? VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT : 0) | (!k && TSTOR ? VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT : 0);
    printf("TEXFORMAT %d features 0x%x (needed 0x%x)\n", f, have, need);
    if ((have & need) != need) { printf("FAIL texture format/tiling lacks features 0x%x\n", need & ~have); return 1; }
    VkImageCreateInfo ii = {VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, .imageType = VK_IMAGE_TYPE_2D, .format = f, .extent = {w, h, 1}, .mipLevels = k ? 1 : LEVELS,
      .arrayLayers = 1, .samples = VK_SAMPLE_COUNT_1_BIT, .tiling = lin ? VK_IMAGE_TILING_LINEAR : VK_IMAGE_TILING_OPTIMAL,
      .usage = VK_IMAGE_USAGE_SAMPLED_BIT | (host ? 0 : VK_IMAGE_USAGE_TRANSFER_DST_BIT) | (!k && TSTOR ? VK_IMAGE_USAGE_STORAGE_BIT : 0),
      .flags = !k && TMUT ? VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT : 0,
      .initialLayout = host ? VK_IMAGE_LAYOUT_PREINITIALIZED : VK_IMAGE_LAYOUT_UNDEFINED};
    VkImageCompressionControlEXT icc = {VK_STRUCTURE_TYPE_IMAGE_COMPRESSION_CONTROL_EXT, .flags = VK_IMAGE_COMPRESSION_DISABLED_EXT};
    if (!k && TNOCOMP) ii.pNext = &icc;
    VkExternalMemoryImageCreateInfo tex_ex = {VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO, .pNext = ii.pNext,
      .handleTypes = AHBMIP ? VK_EXTERNAL_MEMORY_HANDLE_TYPE_ANDROID_HARDWARE_BUFFER_BIT_ANDROID : VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT};
    if (!k && (TEXEXP || AHBMIP)) ii.pNext = &tex_ex;
    if (!k && LEVELS > 1) { // is there such an image?
      ii.usage |= lin ? 0 : VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT; // iOS draws into the levels
      VkImageCompressionControlEXT qc = icc; VkPhysicalDeviceExternalImageFormatInfo qe = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTERNAL_IMAGE_FORMAT_INFO, .pNext = TNOCOMP ? &qc : 0, .handleType = (VkExternalMemoryHandleTypeFlagBits)tex_ex.handleTypes};
      VkPhysicalDeviceImageFormatInfo2 qi = {VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_FORMAT_INFO_2, .pNext = TEXEXP || AHBMIP ? (void *)&qe : TNOCOMP ? (void *)&qc : 0, .format = f, .type = VK_IMAGE_TYPE_2D,
        .tiling = ii.tiling, .usage = ii.usage, .flags = ii.flags};
      VkExternalImageFormatProperties qx = {.sType = VK_STRUCTURE_TYPE_EXTERNAL_IMAGE_FORMAT_PROPERTIES}; VkImageFormatProperties2 qp = {.sType = VK_STRUCTURE_TYPE_IMAGE_FORMAT_PROPERTIES_2, .pNext = TEXEXP || AHBMIP ? &qx : 0};
      VkResult qr = vkGetPhysicalDeviceImageFormatProperties2(pd, &qi, &qp);
      printf("TEXLEVELS asked %u result %d most %u external 0x%x\n", LEVELS, qr, qr ? 0 : qp.imageFormatProperties.maxMipLevels, qx.externalMemoryProperties.externalMemoryFeatures);
      if (qr || qp.imageFormatProperties.maxMipLevels < LEVELS) { printf("RESULT SKIP no such image of %u levels\n", LEVELS); return 0; }
      if (AHBMIP) { AHardwareBuffer_Desc a = {.width = w, .height = h, .layers = 1, .format = TFMT ? 5 : AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM, .usage = AHARDWAREBUFFER_USAGE_GPU_SAMPLED_IMAGE |
          AHARDWAREBUFFER_USAGE_GPU_COLOR_OUTPUT | AHARDWAREBUFFER_USAGE_GPU_MIPMAP_COMPLETE | (AHBMIP == 1 ? AHB_CPU : 0)};
        int e = AHardwareBuffer_allocate(&a, &mipb.b); if (e || !mipb.b) { printf("RESULT SKIP AHardwareBuffer with levels: allocate %d\n", e); return 0; }
        AHardwareBuffer_describe(mipb.b, &a); mipb.stride = a.stride; mipb.bpp = 4; printf("AHB levels %u stride %u\n", LEVELS, a.stride); }
    }
    if (!k && (TSTOR || TMUT || TNOCOMP)) printf("TEXVARIANT storage=%u mutable=%u nocomp=%u\n", TSTOR, TMUT, TNOCOMP);
    CK(vkCreateImage(d, &ii, 0, &timg[k])); VkMemoryRequirements mr; vkGetImageMemoryRequirements(d, timg[k], &mr);
    int mt = host ? memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT)
                  : memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    if (!k && TEXHV) {
      mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT | VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT);
      if (mt < 0) mt = memtype(pd, mr.memoryTypeBits, VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT);
      if (mt < 0) { printf("FAIL texhv: no host-visible memory type for the texture (bits 0x%x)\n", mr.memoryTypeBits); return 1; }
    }
    VkAndroidHardwareBufferPropertiesANDROID ap = {.sType = VK_STRUCTURE_TYPE_ANDROID_HARDWARE_BUFFER_PROPERTIES_ANDROID};
    if (!k && AHBMIP) {
      PFN_vkGetAndroidHardwareBufferPropertiesANDROID get = (PFN_vkGetAndroidHardwareBufferPropertiesANDROID)vkGetDeviceProcAddr(d, "vkGetAndroidHardwareBufferPropertiesANDROID");
      if (!get) { printf("FAIL no vkGetAndroidHardwareBufferPropertiesANDROID\n"); return 1; }
      CK(get(d, mipb.b, &ap)); mr.size = ap.allocationSize; mr.memoryTypeBits = ap.memoryTypeBits; mt = memtype(pd, mr.memoryTypeBits, 0);
    }
    if (mt < 0 && host) { printf("FAIL no host-visible memory type for the texture (bits 0x%x)\n", mr.memoryTypeBits); return 1; }
    if (mt < 0) mt = memtype(pd, mr.memoryTypeBits, 0);
    VkMemoryPropertyFlags mf = memflags(pd, mt);
    printf("TEXIMAGE%s size 0x%llx align 0x%llx memtypes 0x%x type %d flags 0x%x\n", k ? "2" : "", (unsigned long long)mr.size, (unsigned long long)mr.alignment, mr.memoryTypeBits, mt, mf);
    VkDeviceSize toff = 0, tpitch = (VkDeviceSize)w * bpp;
    if (lin) {
      VkImageSubresource isr = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0}; VkSubresourceLayout sl; vkGetImageSubresourceLayout(d, timg[k], &isr, &sl);
      printf("TEXLAYOUT offset 0x%llx size 0x%llx rowPitch 0x%llx\n", (unsigned long long)sl.offset, (unsigned long long)sl.size, (unsigned long long)sl.rowPitch);
      toff = sl.offset; tpitch = sl.rowPitch;
      for (uint32_t l = 1; !k && l < LEVELS; l++) { isr.mipLevel = l; vkGetImageSubresourceLayout(d, timg[k], &isr, &sl);
        printf("TLVLAYOUT %u offset 0x%llx size 0x%llx rowPitch 0x%llx\n", l, (unsigned long long)sl.offset, (unsigned long long)sl.size, (unsigned long long)sl.rowPitch); }
    }
    VkMemoryAllocateInfo ma = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = mr.size, .memoryTypeIndex = (uint32_t)mt};
    VkMemoryDedicatedAllocateInfo xde = {VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, .image = timg[k]};
    VkExportMemoryAllocateInfo xex = {VK_STRUCTURE_TYPE_EXPORT_MEMORY_ALLOCATE_INFO, .pNext = &xde, .handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD_BIT};
    VkImportAndroidHardwareBufferInfoANDROID xim = {VK_STRUCTURE_TYPE_IMPORT_ANDROID_HARDWARE_BUFFER_INFO_ANDROID, .pNext = &xde, .buffer = mipb.b};
    if (!k && TEXEXP) ma.pNext = &xex;
    if (!k && AHBMIP) ma.pNext = &xim;
    CK(vkAllocateMemory(d, &ma, 0, &tmem[k])); CK(vkBindImageMemory(d, timg[k], tmem[k], 0));
    unsigned char *dst = 0;
    if (host || (TMAP && !(!k && AHBMIP) && (mf & VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT))) { void *p; CK(vkMapMemory(d, tmem[k], 0, VK_WHOLE_SIZE, 0, &p)); printf("TEXMAP mapped\n"); if (host) dst = p; if (!k) { texp = p; texn = mr.size; texm = tmem[k]; } }
    if (!host) {
      uint32_t row = !k && UPROW ? UPROW : w; if (!k) tuprow = UPROW;
      VkDeviceSize ssz = !k && TFMT == 4 ? (VkDeviceSize)(w / 4) * (h / 4) * 16 : (VkDeviceSize)row * h * bpp;
      for (uint32_t l = 1; !k && l < LEVELS; l++) { lvoff[l] = ssz; ssz += (VkDeviceSize)lv(w, l) * lv(h, l) * 4; }
      CK(mkbuf(pd, d, ssz, VK_BUFFER_USAGE_TRANSFER_SRC_BIT, &tstage[k], &tsmem[k], &tsp)); dst = tsp; toff = 0; tpitch = (VkDeviceSize)row * bpp;
      if (UPROW && !k) memset(dst, 0x5a, ssz);
    }
    if (!k && LEVELS > 1) for (uint32_t l = 0; l < LEVELS; l++) for (uint32_t y = 0; y < lv(h, l); y++) for (uint32_t x = 0; x < lv(w, l); x++) {
      uint32_t t = lvltexel(x, y, l); if (TFMT) t = swaprb(t); memcpy(dst + lvoff[l] + 4 * ((size_t)y * lv(w, l) + x), &t, 4); }
    else if (!k && TFMT == 4) { // ASTC: one void-extent block per 4x4 texels, colour = texel(bx, by), channels c * 0x0101
      for (uint32_t by = 0; by < h / 4; by++) for (uint32_t bx = 0; bx < w / 4; bx++) {
        unsigned char *p = dst + (by * (w / 4) + bx) * 16; static const unsigned char hd[8] = {0xfc, 0xfd, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff};
        memcpy(p, hd, 8); uint32_t t = texel(bx, by); for (int c = 0; c < 4; c++) { uint16_t v = (uint16_t)((t >> 8 * c & 255) * 0x0101); memcpy(p + 8 + 2 * c, &v, 2); }
      }
    } else for (uint32_t y = 0; y < h; y++) for (uint32_t x = 0; x < w; x++) {
      uint32_t t = k ? T2COL : texel(x, y); unsigned char *p = dst + toff + y * tpitch + x * bpp;
      if (!k && (TFMT == 2 || TFMT == 5)) p[0] = t & 255;
      else if (!k && TFMT == 9) { p[0] = t & 255; p[1] = t >> 8 & 255; }
      else if (!k && TFMT == 3) { for (int c = 0; c < 4; c++) { uint16_t v = half((float)(t >> 8 * c & 255) / 255.0f); memcpy(p + 2 * c, &v, 2); } }
      else if (!k && TFMT == 10) { float v = (float)(y * w + x); memcpy(p, &v, 4); }
      else { if (!k && (TFMT == 1 || TFMT == 11)) t = swaprb(t); memcpy(p, &t, 4); }
    }
    view:; VkComponentSwizzle cs[4] = {0, 0, 0, 0};
    if (!k && SWZ[0]) for (int c = 0; c < 4; c++) cs[c] = SWZ[c] == '0' ? VK_COMPONENT_SWIZZLE_ZERO : SWZ[c] == '1' ? VK_COMPONENT_SWIZZLE_ONE
      : SWZ[c] == 'r' ? VK_COMPONENT_SWIZZLE_R : SWZ[c] == 'g' ? VK_COMPONENT_SWIZZLE_G : SWZ[c] == 'b' ? VK_COMPONENT_SWIZZLE_B : VK_COMPONENT_SWIZZLE_A;
    VkImageViewCreateInfo vi = {VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, .image = timg[k], .viewType = VK_IMAGE_VIEW_TYPE_2D, .format = f,
      .components = {cs[0], cs[1], cs[2], cs[3]}, .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, k ? 0 : BASELV, k ? 1 : VIEWLV, 0, 1}};
    CK(vkCreateImageView(d, &vi, 0, &tview[k]));
    if (k && TEX2 == 2) { tsamp[1] = tsamp[0]; continue; }
    VkSamplerCreateInfo sci = {VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, .magFilter = (VkFilter)(k ? 0 : MAGF), .minFilter = (VkFilter)(k ? 0 : MINF),
      .mipmapMode = (VkSamplerMipmapMode)(k ? 0 : MIPMODE), .addressModeU = (VkSamplerAddressMode)(k ? 2 : ADDRU), .addressModeV = (VkSamplerAddressMode)(k ? 2 : ADDRV),
      .addressModeW = (VkSamplerAddressMode)(k ? 2 : ADDRU), .mipLodBias = k ? 0 : LODBIAS, .anisotropyEnable = !k && ANISO > 1, .maxAnisotropy = (float)(k ? 1 : ANISO),
      .maxLod = k ? 0 : LEVELS > 1 ? VK_LOD_CLAMP_NONE : MAXLOD, .borderColor = k ? VK_BORDER_COLOR_FLOAT_OPAQUE_WHITE : (VkBorderColor)BORDER, .unnormalizedCoordinates = !k && UNNORM};
    CK(vkCreateSampler(d, &sci, 0, &tsamp[k]));
  }
  if (TEX || INATT) {
    VkDescriptorSetLayoutBinding lb[4]; uint32_t nb = 0; VkDescriptorPoolSize ps[2]; uint32_t nps = 0;
    for (uint32_t k = 0; k < (TEX ? 1 + (TEX2 ? 1 : 0) : 0); k++) lb[nb++] = (VkDescriptorSetLayoutBinding){k, VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0};
    if (nb) ps[nps++] = (VkDescriptorPoolSize){VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, nb};
    if (INATT) { lb[nb++] = (VkDescriptorSetLayoutBinding){2, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0}; ps[nps++] = (VkDescriptorPoolSize){VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, INATTK2 != 9 ? 2 : 1};
      if (INATTK2 != 9) lb[nb++] = (VkDescriptorSetLayoutBinding){3, VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT, 1, VK_SHADER_STAGE_FRAGMENT_BIT, 0}; }
    VkDescriptorSetLayoutCreateInfo lci = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO, .bindingCount = nb, .pBindings = lb};
    CK(vkCreateDescriptorSetLayout(d, &lci, 0, &dsl));
    VkDescriptorPoolCreateInfo pci = {VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = 1, .poolSizeCount = nps, .pPoolSizes = ps};
    VkDescriptorPool dp; CK(vkCreateDescriptorPool(d, &pci, 0, &dp));
    VkDescriptorSetAllocateInfo dai = {VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO, .descriptorPool = dp, .descriptorSetCount = 1, .pSetLayouts = &dsl};
    CK(vkAllocateDescriptorSets(d, &dai, &dset));
    VkDescriptorImageInfo dii[4] = {{tsamp[0], tview[0], VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL}, {tsamp[1], tview[1], VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL},
                                    {0, view[INATTK], VK_IMAGE_LAYOUT_GENERAL}, {0, view[INATTK2 != 9 ? INATTK2 : 0], VK_IMAGE_LAYOUT_GENERAL}};
    VkWriteDescriptorSet wds[4]; uint32_t nw = 0;
    for (uint32_t j = 0; j < nb; j++) wds[nw++] = (VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = dset, .dstBinding = lb[j].binding, .descriptorCount = 1,
      .descriptorType = lb[j].descriptorType, .pImageInfo = &dii[lb[j].binding]};
    vkUpdateDescriptorSets(d, nw, wds, 0, 0);
  }

  // Render pass: clear colour (and depth), store colour, end in TRANSFER_SRC for the copy.
  // at[0..NATT-1] colour, at[NATT] depth. Extra colour attachments: clear, store (transient: DONT_CARE).
  VkAttachmentDescription at[4]; VkAttachmentReference cref[3], dref = {NATT, VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL}, iref[2] = {{INATTK, VK_IMAGE_LAYOUT_GENERAL}, {INATTK2 != 9 ? INATTK2 : 0, VK_IMAGE_LAYOUT_GENERAL}};
  for (uint32_t i = 0; i < NATT; i++) {
    const int tr = TRM >> i & 1, nost = tr || (STM >> i & 1);
    const VkAttachmentLoadOp lo = LDM >> i & 1 ? VK_ATTACHMENT_LOAD_OP_LOAD : DCM >> i & 1 ? VK_ATTACHMENT_LOAD_OP_DONT_CARE : VK_ATTACHMENT_LOAD_OP_CLEAR;
    at[i] = (VkAttachmentDescription){0, i ? afmt(AFMT[i]) : cf, VK_SAMPLE_COUNT_1_BIT, lo, nost ? VK_ATTACHMENT_STORE_OP_DONT_CARE : VK_ATTACHMENT_STORE_OP_STORE,
      VK_ATTACHMENT_LOAD_OP_DONT_CARE, VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_IMAGE_LAYOUT_UNDEFINED, nost ? VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL : VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL};
    cref[i] = (VkAttachmentReference){i, INATT && (i == INATTK || i == INATTK2) ? VK_IMAGE_LAYOUT_GENERAL : VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL};
  }
  at[NATT] = (VkAttachmentDescription){0, df, VK_SAMPLE_COUNT_1_BIT, VK_ATTACHMENT_LOAD_OP_CLEAR, VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_ATTACHMENT_LOAD_OP_DONT_CARE,
     VK_ATTACHMENT_STORE_OP_DONT_CARE, VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL};
  VkSubpassDescription sp = {0, VK_PIPELINE_BIND_POINT_GRAPHICS, .inputAttachmentCount = INATT + (INATTK2 != 9), .pInputAttachments = iref, .colorAttachmentCount = NATT, .pColorAttachments = cref,
    .pDepthStencilAttachment = DEPTH ? &dref : 0};
  VkSubpassDependency dep[2] = {{0, VK_SUBPASS_EXTERNAL, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT,
    VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT, 0},
    {0, 0, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, VK_ACCESS_INPUT_ATTACHMENT_READ_BIT,
     VK_DEPENDENCY_BY_REGION_BIT}};
  VkRenderPassCreateInfo rpc = {VK_STRUCTURE_TYPE_RENDER_PASS_CREATE_INFO, .attachmentCount = NATT + DEPTH, .pAttachments = at,
    .subpassCount = 1, .pSubpasses = &sp, .dependencyCount = 1 + INATT, .pDependencies = dep};
  VkRenderPass rp = 0, rp0 = 0;
  if (HAVE_FPRE && !DYN) { // the prefill pass: same attachment, CLEAR, stored, left in colour-attachment layout for the load pass
    VkAttachmentDescription a0 = at[0]; a0.loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR; a0.finalLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
    VkRenderPassCreateInfo r0 = rpc; r0.pAttachments = &a0; r0.attachmentCount = 1; r0.dependencyCount = 0; CK(vkCreateRenderPass(d, &r0, 0, &rp0));
    at[0].initialLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
  }
  if (PRELOAD) at[0].initialLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
  if (!DYN) CK(vkCreateRenderPass(d, &rpc, 0, &rp));
  VkFramebufferCreateInfo fbc = {VK_STRUCTURE_TYPE_FRAMEBUFFER_CREATE_INFO, .renderPass = rp, .attachmentCount = NATT + DEPTH, .pAttachments = view,
    .width = W, .height = H, .layers = 1};
  VkFramebuffer fb = 0; if (!DYN) CK(vkCreateFramebuffer(d, &fbc, 0, &fb));

  // Pipeline (also built for clear=1, so that only the command buffer differs).
  const uint32_t vpc = PC3 ? 48 : 32; // vertex push bytes; the fragment colour follows
  VkPushConstantRange pcr[2] = {{VK_SHADER_STAGE_VERTEX_BIT, 0, vpc}, {VK_SHADER_STAGE_FRAGMENT_BIT, vpc, 16}};
  VkPipelineLayoutCreateInfo plc = {VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .pushConstantRangeCount = VB ? 1 : 2, .pPushConstantRanges = VB ? &pcr[1] : pcr};
  if (TEX || INATT) { plc.setLayoutCount = 1; plc.pSetLayouts = &dsl; }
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
  VkPipelineColorBlendAttachmentState cba = {.colorWriteMask = 0xf}, cbav[3];
  VkPipelineColorBlendStateCreateInfo cbs = {VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO, .attachmentCount = NATT, .pAttachments = cbav,
    .blendConstants = {0.25f, 0.5f, 0.75f, 1.0f}};
  VkDynamicState dyn = VK_DYNAMIC_STATE_SCISSOR;
  VkPipelineDynamicStateCreateInfo dys = {VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, .dynamicStateCount = 1, .pDynamicStates = &dyn};
  VkGraphicsPipelineCreateInfo gpc = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .stageCount = 2, .pStages = st, .pVertexInputState = &vis,
    .pInputAssemblyState = &ias, .pViewportState = &vps, .pRasterizationState = &rs, .pMultisampleState = &ms, .pDepthStencilState = DEPTH ? &ds : 0,
    .pColorBlendState = &cbs, .pDynamicState = DYNSC ? &dys : 0, .layout = pl, .renderPass = rp};
  // dyn: the formats in place of a pass object, and the runtime's state
  VkFormat rfm[3]; for (uint32_t i = 0; i < NATT; i++) rfm[i] = i ? afmt(AFMT[i]) : cf;
  VkPipelineRenderingCreateInfo prc = {VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO, .colorAttachmentCount = NATT, .pColorAttachmentFormats = rfm,
    .depthAttachmentFormat = DS8 ? df : VK_FORMAT_UNDEFINED, .stencilAttachmentFormat = DS8 ? df : VK_FORMAT_UNDEFINED};
  const VkStencilOpState sop = {VK_STENCIL_OP_KEEP, VK_STENCIL_OP_REPLACE, VK_STENCIL_OP_KEEP, STEN ? VK_COMPARE_OP_NOT_EQUAL : VK_COMPARE_OP_ALWAYS, 0xff, 0xff, SREF};
  VkPipelineDepthStencilStateCreateInfo ds8 = {VK_STRUCTURE_TYPE_PIPELINE_DEPTH_STENCIL_STATE_CREATE_INFO, .depthCompareOp = VK_COMPARE_OP_ALWAYS, .stencilTestEnable = STEN, .front = sop, .back = sop};
  VkDynamicState dst5[18] = {VK_DYNAMIC_STATE_ATTACHMENT_FEEDBACK_LOOP_ENABLE_EXT, VK_DYNAMIC_STATE_VIEWPORT_WITH_COUNT, VK_DYNAMIC_STATE_SCISSOR_WITH_COUNT, VK_DYNAMIC_STATE_CULL_MODE, VK_DYNAMIC_STATE_FRONT_FACE,
    VK_DYNAMIC_STATE_PRIMITIVE_TOPOLOGY, VK_DYNAMIC_STATE_PRIMITIVE_RESTART_ENABLE, VK_DYNAMIC_STATE_DEPTH_TEST_ENABLE, VK_DYNAMIC_STATE_DEPTH_WRITE_ENABLE, VK_DYNAMIC_STATE_DEPTH_COMPARE_OP,
    VK_DYNAMIC_STATE_STENCIL_TEST_ENABLE, VK_DYNAMIC_STATE_STENCIL_OP, VK_DYNAMIC_STATE_STENCIL_COMPARE_MASK, VK_DYNAMIC_STATE_STENCIL_WRITE_MASK, VK_DYNAMIC_STATE_STENCIL_REFERENCE,
    VK_DYNAMIC_STATE_DEPTH_BIAS, VK_DYNAMIC_STATE_DEPTH_BIAS_ENABLE, VK_DYNAMIC_STATE_BLEND_CONSTANTS};
  VkPipelineDynamicStateCreateInfo dy5 = {VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO, .dynamicStateCount = DYN >= 5 ? 18 : 1, .pDynamicStates = dst5};
  if (DYN) {
    if (DYNSC && DYN >= 2) { printf("bad option value (dynsc with dyn>1)\n"); return 2; }
    gpc.pNext = &prc; if (DS8 || DYN >= 5) gpc.pDepthStencilState = &ds8;
    if (DYN >= 2) gpc.pDynamicState = &dy5;
    if (DYN >= 5) { vps.viewportCount = 0; vps.pViewports = 0; vps.scissorCount = 0; vps.pScissors = 0; }
  }
  // pi[0]: first draw (opaque when draws=2), pi[1]: the last draw (blend= applies). One pipeline unless draws=2 and blend.
  // pipes=N (2-3): pipeline k uses tri.frag.spv / tri_p1.frag.spv / tri_p2.frag.spv; draw d uses pipeline d % N.
  VkPipeline pi[3]; const int npipe = PIPES > 1 ? (int)PIPES : DRAWS == 2 && (BLEND || HAVE_ATTBL) ? 2 : 1;
  VkShaderModule fmk[3] = {fm, fm, fm};
  for (uint32_t k = 1; k < PIPES; k++) {
    uint32_t *fk; size_t fkl; char nm[32]; snprintf(nm, sizeof nm, "tri_p%u.frag.spv", k);
    if (load(nm, &fk, &fkl)) return 1;
    VkShaderModuleCreateInfo smk = {VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO, .codeSize = fkl, .pCode = fk}; CK(vkCreateShaderModule(d, &smk, 0, &fmk[k]));
  }
  for (int k = 0; k < npipe; k++) {
    int bl = k == npipe - 1 ? (int)BLEND : 0;
    cba = (VkPipelineColorBlendAttachmentState){.colorWriteMask = WMASK};
    if (bl == 1) cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_SRC_ALPHA, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, 0xf};
    if (bl == 2) cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE, VK_BLEND_OP_ADD, 0xf};
    if (bl == 3) cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, 0xf};
    if (bl == 4) cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_SRC_COLOR, VK_BLEND_FACTOR_ONE_MINUS_SRC_COLOR, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ZERO, VK_BLEND_OP_ADD, 0xf};
    if (bl == 5) cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_DST_ALPHA, VK_BLEND_FACTOR_ZERO, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ZERO, VK_BLEND_OP_ADD, 0xf};
    if (bl == 7) cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_ZERO, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_ZERO, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_OP_ADD, 0xf};
    if (bl == 6) cba = (VkPipelineColorBlendAttachmentState){VK_TRUE, VK_BLEND_FACTOR_CONSTANT_COLOR, VK_BLEND_FACTOR_ONE_MINUS_CONSTANT_COLOR, VK_BLEND_OP_ADD,
      VK_BLEND_FACTOR_CONSTANT_ALPHA, VK_BLEND_FACTOR_ONE_MINUS_CONSTANT_ALPHA, VK_BLEND_OP_ADD, 0xf};
    cba.colorWriteMask = WMASK; for (uint32_t j = 0; j < NATT; j++) cbav[j] = cba;
    if (HAVE_ATTBL || ATTWM[0] != 16) for (uint32_t j = 0; j < NATT; j++) { // capmix: per-attachment blend / mask
      VkPipelineColorBlendAttachmentState c = {.colorWriteMask = 0xf}; int b = k == npipe - 1 && ATTBL[j] > 0 ? ATTBL[j] : 0;
      static const VkBlendFactor SF[8] = {0, VK_BLEND_FACTOR_SRC_ALPHA, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE, 0, 0, 0, VK_BLEND_FACTOR_ZERO};
      static const VkBlendFactor DF[8] = {0, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, 0, 0, 0, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA};
      if (b && b != 1 && b != 2 && b != 3 && b != 7) { printf("attbl: only 1 2 3 7\n"); return 2; }
      if (b) c = (VkPipelineColorBlendAttachmentState){VK_TRUE, SF[b], DF[b], VK_BLEND_OP_ADD, b == 1 ? VK_BLEND_FACTOR_ONE : SF[b], DF[b], VK_BLEND_OP_ADD, 0xf};
      c.colorWriteMask = ATTWM[j] != 16 ? ATTWM[j] : WMASK; cbav[j] = c; }
    st[1].module = fmk[k];
    if (DYN < 4) { CK(vkCreateGraphicsPipelines(d, 0, 1, &gpc, 0, &pi[k])); continue; }
    VkPipeline part[2];
    for (int j = 0; j < 2; j++) { // the vertex half, then the fragment half with the outputs; each is handed all the state
      VkGraphicsPipelineLibraryCreateInfoEXT li = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_LIBRARY_CREATE_INFO_EXT, .pNext = &prc, .flags = j ? VK_GRAPHICS_PIPELINE_LIBRARY_FRAGMENT_SHADER_BIT_EXT |
        VK_GRAPHICS_PIPELINE_LIBRARY_FRAGMENT_OUTPUT_INTERFACE_BIT_EXT : VK_GRAPHICS_PIPELINE_LIBRARY_VERTEX_INPUT_INTERFACE_BIT_EXT | VK_GRAPHICS_PIPELINE_LIBRARY_PRE_RASTERIZATION_SHADERS_BIT_EXT};
      VkGraphicsPipelineCreateInfo g = gpc; g.pNext = &li; g.flags = VK_PIPELINE_CREATE_LIBRARY_BIT_KHR; g.stageCount = 1; g.pStages = &st[j]; CK(vkCreateGraphicsPipelines(d, 0, 1, &g, 0, &part[j]));
    }
    VkPipelineLibraryCreateInfoKHR ln = {VK_STRUCTURE_TYPE_PIPELINE_LIBRARY_CREATE_INFO_KHR, .libraryCount = 2, .pLibraries = part};
    VkGraphicsPipelineCreateInfo g = {VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, .pNext = &ln, .layout = pl}; CK(vkCreateGraphicsPipelines(d, 0, 1, &g, 0, &pi[k]));
  }
  if (npipe == 1) pi[1] = pi[0];
  if (HAVE_ATTBL) BLEND = ATTBL[READATT] > 0 ? (uint32_t)ATTBL[READATT] : 0; // the check models the read attachment
  if (ATTWM[READATT] != 16) WMASK = ATTWM[READATT];

  // Host-visible buffers: vertex positions (vb=1) and the readback.
  VkBuffer buf[2]; VkDeviceMemory bmem[2]; void *bp[2];
  const uint32_t nvert = TRIS * 3 * DRAWS;
  VkDeviceSize bsz[2] = {NEWOPT ? (VkDeviceSize)nvert * VSTRIDE : (VkDeviceSize)TRIS * 3 * 8, (VkDeviceSize)W * H * (HALF ? 8 : 4)};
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
  uint32_t *px = bp[1]; for (uint32_t i = 0; i < W * H * (HALF ? 2 : 1); i++) px[i] = 0xdeadbeef;
  struct { float v[6]; int32_t n; float pad; float c[4]; } pc, pc2;
  memcpy(pc.v, BASE[POS], sizeof pc.v); pc.n = (int32_t)TRIS; pc.pad = 0;
  for (int i = 0; i < 4; i++) pc.c[i] = HAVE_FCOL ? FCOL[i] : (float)(COLOUR >> (8 * i) & 0xff) / 255.0f;
  pc2 = pc; memcpy(pc2.v, BASE[POS2], sizeof pc2.v);
  for (int i = 0; i < 4; i++) pc2.c[i] = HAVE_FCOL2 ? FCOL2[i] : (float)(COLOUR2 >> (8 * i) & 0xff) / 255.0f;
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
    for (uint32_t k = 0; k < 1 + (TEX2 ? 1u : 0u); k++) {
    VkImageMemoryBarrier tb = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = THOST ? VK_ACCESS_HOST_WRITE_BIT : 0,
      .dstAccessMask = THOST ? VK_ACCESS_SHADER_READ_BIT : VK_ACCESS_TRANSFER_WRITE_BIT,
      .oldLayout = THOST ? VK_IMAGE_LAYOUT_PREINITIALIZED : VK_IMAGE_LAYOUT_UNDEFINED,
      .newLayout = THOST ? VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL : VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
      .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = timg[k], .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, k ? 1 : LEVELS, 0, 1}};
    if (!k && TAHB) { tb.srcAccessMask = 0; tb.dstAccessMask = VK_ACCESS_SHADER_READ_BIT; tb.oldLayout = VK_IMAGE_LAYOUT_GENERAL; tb.newLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
      tb.srcQueueFamilyIndex = VK_QUEUE_FAMILY_FOREIGN_EXT; tb.dstQueueFamilyIndex = 0;
      vkCmdPipelineBarrier(ub, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, 0, 0, 0, 0, 0, 1, &tb); continue; }
    if (k) { tb.srcAccessMask = 0; tb.dstAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT; tb.oldLayout = VK_IMAGE_LAYOUT_UNDEFINED; tb.newLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL; }
    if (k) vkCmdPipelineBarrier(ub, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, 0, 0, 0, 1, &tb);
    else vkCmdPipelineBarrier(ub, THOST ? VK_PIPELINE_STAGE_HOST_BIT : VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT,
      THOST ? VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT : VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, 0, 0, 0, 1, &tb);
    if (k || !THOST) {
      VkBufferImageCopy c = {0, k ? 0 : tuprow, 0, {VK_IMAGE_ASPECT_COLOR_BIT, 0, 0, 1}, {0, 0, 0}, {tupw[k], tuph[k], 1}};
      vkCmdCopyBufferToImage(ub, tstage[k], timg[k], VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &c);
      for (uint32_t l = 1; !k && l < LEVELS; l++) {
        VkBufferImageCopy cl = {lvoff[l], 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, l, 0, 1}, {0, 0, 0}, {lv(TW, l), lv(TH, l), 1}};
        vkCmdCopyBufferToImage(ub, tstage[k], timg[k], VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &cl);
      }
      tb.srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT; tb.dstAccessMask = VK_ACCESS_SHADER_READ_BIT;
      tb.oldLayout = VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL; tb.newLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
      vkCmdPipelineBarrier(ub, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, 0, 0, 0, 0, 0, 1, &tb);
    }
    }
    CK(vkEndCommandBuffer(ub)); si.pCommandBuffers = &ub;
    printf("SUBMIT upload\n"); fflush(stdout);
    CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));
    si.pCommandBuffers = &cb[0];
  }

  if (PRELOAD) { // a barrier alone: the CPU's contents become colour 0's
    VkCommandBuffer pb; VkCommandBufferAllocateInfo pai = cai; pai.commandBufferCount = 1; CK(vkAllocateCommandBuffers(d, &pai, &pb));
    VkImageMemoryBarrier b = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = AHBT ? 0 : VK_ACCESS_HOST_WRITE_BIT, .dstAccessMask = VK_ACCESS_COLOR_ATTACHMENT_READ_BIT | VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
      .oldLayout = AHBT ? VK_IMAGE_LAYOUT_GENERAL : VK_IMAGE_LAYOUT_PREINITIALIZED, .newLayout = DYN >= 6 ? VK_IMAGE_LAYOUT_GENERAL : VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
      .srcQueueFamilyIndex = AHBT ? VK_QUEUE_FAMILY_FOREIGN_EXT : VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = AHBT ? 0 : VK_QUEUE_FAMILY_IGNORED, .image = img[0], .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1}};
    vkBeginCommandBuffer(pb, &bg);
    vkCmdPipelineBarrier(pb, AHBT ? VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT : VK_PIPELINE_STAGE_HOST_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, 0, 0, 0, 0, 0, 1, &b); CK(vkEndCommandBuffer(pb));
    if (!fe) CK(vkCreateFence(d, &fci, 0, &fe));
    si.pCommandBuffers = &pb; printf("SUBMIT preload barrier\n"); fflush(stdout);
    CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));
    si.pCommandBuffers = &cb[0];
  }
  VkRenderingAttachmentInfo ra[3], rds; VkRenderingInfo ri;
  if (DYN) { // the layouts, in a submit of their own: the render submit holds the rendering alone
    VkCommandBuffer pb; VkCommandBufferAllocateInfo pai = cai; pai.commandBufferCount = 1; CK(vkAllocateCommandBuffers(d, &pai, &pb));
    vkBeginCommandBuffer(pb, &bg);
    for (uint32_t i = PRELOAD ? 1 : 0; i < NATT + DS8; i++) { const int z = i == NATT;
      VkImageMemoryBarrier b = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .dstAccessMask = z ? VK_ACCESS_DEPTH_STENCIL_ATTACHMENT_WRITE_BIT : VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, .oldLayout = VK_IMAGE_LAYOUT_UNDEFINED,
        .newLayout = DYN >= 6 ? VK_IMAGE_LAYOUT_GENERAL : z ? VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL : VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
        .image = img[i], .subresourceRange = {z ? VK_IMAGE_ASPECT_DEPTH_BIT | VK_IMAGE_ASPECT_STENCIL_BIT : VK_IMAGE_ASPECT_COLOR_BIT, 0, i ? 1 : TLEVELS, 0, 1}};
      vkCmdPipelineBarrier(pb, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, z ? VK_PIPELINE_STAGE_EARLY_FRAGMENT_TESTS_BIT : VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, 0, 0, 0, 0, 0, 1, &b); }
    CK(vkEndCommandBuffer(pb)); if (!fe) CK(vkCreateFence(d, &fci, 0, &fe));
    si.pCommandBuffers = &pb; printf("SUBMIT layouts\n"); fflush(stdout);
    CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));
    si.pCommandBuffers = &cb[0];
    for (uint32_t i = 0; i < NATT; i++) ra[i] = (VkRenderingAttachmentInfo){VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = view[i], .imageLayout = DYN >= 6 ? VK_IMAGE_LAYOUT_GENERAL : VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
      .loadOp = LDM >> i & 1 ? VK_ATTACHMENT_LOAD_OP_LOAD : DCM >> i & 1 ? VK_ATTACHMENT_LOAD_OP_DONT_CARE : VK_ATTACHMENT_LOAD_OP_CLEAR,
      .storeOp = (TRM | STM) >> i & 1 ? VK_ATTACHMENT_STORE_OP_DONT_CARE : VK_ATTACHMENT_STORE_OP_STORE};
    rds = (VkRenderingAttachmentInfo){VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO, .imageView = DS8 ? view[NATT] : 0, .imageLayout = DYN >= 6 ? VK_IMAGE_LAYOUT_GENERAL : VK_IMAGE_LAYOUT_DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
      .loadOp = DSCLR ? VK_ATTACHMENT_LOAD_OP_CLEAR : VK_ATTACHMENT_LOAD_OP_DONT_CARE, .storeOp = VK_ATTACHMENT_STORE_OP_DONT_CARE, .clearValue.depthStencil = {1, 0}};
    ri = (VkRenderingInfo){VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = sc, .layerCount = 1, .colorAttachmentCount = NATT, .pColorAttachments = ra, .pDepthAttachment = DS8 ? &rds : 0, .pStencilAttachment = DS8 ? &rds : 0};
  }
  if (HAVE_FPRE && !PRELOAD) {
    VkCommandBuffer pb; VkCommandBufferAllocateInfo pai = cai; pai.commandBufferCount = 1; CK(vkAllocateCommandBuffers(d, &pai, &pb));
    VkClearValue pv; for (int i = 0; i < 4; i++) pv.color.float32[i] = FPRE[i];
    VkRenderPassBeginInfo pbi = {VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, .renderPass = rp0, .framebuffer = fb, .renderArea = {{0, 0}, {W, H}}, .clearValueCount = 1, .pClearValues = &pv};
    vkBeginCommandBuffer(pb, &bg);
    if (DYN) { VkRenderingAttachmentInfo a0 = ra[0]; a0.loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR; a0.clearValue = pv; VkRenderingInfo r0 = {VK_STRUCTURE_TYPE_RENDERING_INFO, .renderArea = sc, .layerCount = 1,
      .colorAttachmentCount = 1, .pColorAttachments = &a0}; vkCmdBeginRendering_(pb, &r0); vkCmdEndRendering_(pb); }
    else { vkCmdBeginRenderPass(pb, &pbi, VK_SUBPASS_CONTENTS_INLINE); vkCmdEndRenderPass(pb); }
    CK(vkEndCommandBuffer(pb));
    if (!fe) CK(vkCreateFence(d, &fci, 0, &fe));
    si.pCommandBuffers = &pb; printf("SUBMIT prefill\n"); fflush(stdout);
    CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));
    si.pCommandBuffers = &cb[0];
  }
  // Submit 1: the render pass alone.
  VkClearValue cv[4];
  for (uint32_t i = 0; i < NATT; i++) { cv[i].color.float32[0] = 0; cv[i].color.float32[1] = 0; cv[i].color.float32[2] = 0x40 / 255.0f; cv[i].color.float32[3] = 1; }
  if (HAVE_FCLR) for (int i = 0; i < 4; i++) cv[0].color.float32[i] = FCLR[i];
  cv[NATT].depthStencil.depth = 1; cv[NATT].depthStencil.stencil = 0;
  VkRenderPassBeginInfo rbi = {VK_STRUCTURE_TYPE_RENDER_PASS_BEGIN_INFO, .renderPass = rp, .framebuffer = fb, .renderArea = sc, .clearValueCount = NATT + DEPTH, .pClearValues = cv};
  if (ZCLR) for (uint32_t i = 1; i < NATT; i++) memset(&cv[i], 0, sizeof cv[i]);
  vkBeginCommandBuffer(cb[0], &bg);
  if (DYN) {
    for (uint32_t i = 0; i < NATT; i++) ra[i].clearValue = cv[i];
    vkCmdBeginRendering_(cb[0], &ri);
    if (DYN >= 2) { FN(vkCmdSetAttachmentFeedbackLoopEnableEXT) vkCmdSetAttachmentFeedbackLoopEnableEXT_(cb[0], 0); }
    if (DYN >= 5) {
      FN(vkCmdSetViewportWithCount) FN(vkCmdSetScissorWithCount) FN(vkCmdSetCullMode) FN(vkCmdSetFrontFace) FN(vkCmdSetPrimitiveTopology) FN(vkCmdSetPrimitiveRestartEnable) FN(vkCmdSetDepthTestEnable)
      FN(vkCmdSetDepthWriteEnable) FN(vkCmdSetDepthCompareOp) FN(vkCmdSetStencilTestEnable) FN(vkCmdSetStencilOp) FN(vkCmdSetDepthBiasEnable)
      vkCmdSetViewportWithCount_(cb[0], 1, &vp); vkCmdSetScissorWithCount_(cb[0], 1, HAVE_SC ? &scis : &sc); vkCmdSetCullMode_(cb[0], VK_CULL_MODE_NONE); vkCmdSetFrontFace_(cb[0], VK_FRONT_FACE_COUNTER_CLOCKWISE);
      vkCmdSetPrimitiveTopology_(cb[0], VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST); vkCmdSetPrimitiveRestartEnable_(cb[0], VK_FALSE); vkCmdSetDepthTestEnable_(cb[0], VK_FALSE); vkCmdSetDepthWriteEnable_(cb[0], VK_FALSE);
      vkCmdSetDepthCompareOp_(cb[0], VK_COMPARE_OP_ALWAYS); vkCmdSetStencilTestEnable_(cb[0], STEN); vkCmdSetStencilOp_(cb[0], VK_STENCIL_FACE_FRONT_AND_BACK, sop.failOp, sop.passOp, sop.depthFailOp, sop.compareOp);
      vkCmdSetStencilCompareMask(cb[0], VK_STENCIL_FACE_FRONT_AND_BACK, 0xff); vkCmdSetStencilWriteMask(cb[0], VK_STENCIL_FACE_FRONT_AND_BACK, 0xff); vkCmdSetStencilReference(cb[0], VK_STENCIL_FACE_FRONT_AND_BACK, SREF);
      vkCmdSetDepthBias(cb[0], 0, 0, 0); vkCmdSetDepthBiasEnable_(cb[0], VK_FALSE); vkCmdSetBlendConstants(cb[0], cbs.blendConstants);
    }
  } else vkCmdBeginRenderPass(cb[0], &rbi, VK_SUBPASS_CONTENTS_INLINE);
  if (!CLEARONLY) {
    for (uint32_t dr = 0; dr < DRAWS; dr++) {
      if (PIPES > 1) { if (dr == 0 || dr % PIPES != (dr - 1) % PIPES) vkCmdBindPipeline(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pi[dr % PIPES]); }
      else if (dr == 0 || pi[1] != pi[0]) vkCmdBindPipeline(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pi[dr ? 1 : 0]);
      if (dr == 0 && DYNSC) vkCmdSetScissor(cb[0], 0, 1, &scis);
      if (dr && INATT) { // framebuffer-local dependency between the two draws (the self-dependency of the subpass)
        VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, .dstAccessMask = VK_ACCESS_INPUT_ATTACHMENT_READ_BIT};
        vkCmdPipelineBarrier(cb[0], VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT, VK_DEPENDENCY_BY_REGION_BIT, 1, &mb, 0, 0, 0, 0);
      }
      if (dr == 0 && (TEX || INATT)) vkCmdBindDescriptorSets(cb[0], VK_PIPELINE_BIND_POINT_GRAPHICS, pl, 0, 1, &dset, 0, 0);
      void *pcd = dr & 1 ? (void *)&pc2 : (void *)&pc;
      if (PC3) vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_VERTEX_BIT, 0, 48, pc3v);
      else if (!VB) vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_VERTEX_BIT, 0, 32, pcd);
      vkCmdPushConstants(cb[0], pl, VK_SHADER_STAGE_FRAGMENT_BIT, vpc, 16, dr & 1 ? pc2.c : pc.c);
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
  if (DYN) vkCmdEndRendering_(cb[0]); else vkCmdEndRenderPass(cb[0]);
  CK(vkEndCommandBuffer(cb[0]));
  if (!fe) CK(vkCreateFence(d, &fci, 0, &fe));
  printf("SUBMIT render\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull)); CK(vkResetFences(d, 1, &fe));

  if (TEXDUMP) { // the texture's bytes as they lie in memory: its own mapping, or a lock's, whose length is not known, through the kernel
    // (which reads no mapping of the driver's: capui1's dumps are empty for that)
    FILE *f = 0; unsigned char *base = texp; VkDeviceSize n_ = texn, at_ = 0;
    if (AHBMIP == 1) { void *v = 0; int e = AHardwareBuffer_lock(mipb.b, AHARDWAREBUFFER_USAGE_CPU_READ_OFTEN, -1, 0, &v); printf("AHB levels lock %d\n", e); base = e ? 0 : v; n_ = 8u << 20; }
    else if (base) { VkMappedMemoryRange mm = {VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE, .memory = texm, .size = VK_WHOLE_SIZE}; CK(vkInvalidateMappedMemoryRanges(d, 1, &mm)); }
    if (base && !(f = fopen(TEXDUMP, "wb"))) { printf("FAIL cannot write %s\n", TEXDUMP); return 1; }
    static unsigned char pg[4096];
    while (base && at_ < n_) { if (AHBMIP) { if (!readsafe(pg, base + at_, sizeof pg)) break; } else memcpy(pg, base + at_, sizeof pg); fwrite(pg, 1, sizeof pg, f); at_ += sizeof pg; }
    if (f) fclose(f);
    printf("TEXDUMP %llu bytes\n", (unsigned long long)at_);
  }
  if (NOCHECK) { printf("RESULT NOCHECK (render submitted, no copy)\n"); return 0; }
  // Submit 2: copy the colour image to the host buffer.
  vkBeginCommandBuffer(cb[1], &bg);
  VkImageMemoryBarrier ib = {VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, .dstAccessMask = VK_ACCESS_TRANSFER_READ_BIT,
    .oldLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, .newLayout = VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED,
    .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .image = img[READATT], .subresourceRange = {VK_IMAGE_ASPECT_COLOR_BIT, READATT ? 0 : TLEVEL, 1, 0, 1}};
  if (DYN) ib.oldLayout = DYN >= 6 ? VK_IMAGE_LAYOUT_GENERAL : VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
  vkCmdPipelineBarrier(cb[1], VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT, 0, 0, 0, 0, 0, 1, &ib);
  VkBufferImageCopy bic = {0, 0, 0, {VK_IMAGE_ASPECT_COLOR_BIT, READATT ? 0 : TLEVEL, 0, 1}, {0, 0, 0}, {W, H, 1}};
  vkCmdCopyImageToBuffer(cb[1], img[READATT], VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, buf[1], 1, &bic);
  VkBufferMemoryBarrier bb = {VK_STRUCTURE_TYPE_BUFFER_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT,
    .srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED, .buffer = buf[1], .size = VK_WHOLE_SIZE};
  vkCmdPipelineBarrier(cb[1], VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 0, 0, 1, &bb, 0, 0);
  if (AHBT) { // give the buffer back for the CPU's lock
    VkImageMemoryBarrier rb = ib; rb.srcAccessMask = 0; rb.dstAccessMask = 0; rb.newLayout = VK_IMAGE_LAYOUT_GENERAL; rb.srcQueueFamilyIndex = 0; rb.dstQueueFamilyIndex = VK_QUEUE_FAMILY_FOREIGN_EXT;
    vkCmdPipelineBarrier(cb[1], VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, 0, 0, 0, 0, 0, 1, &rb);
  }
  CK(vkEndCommandBuffer(cb[1])); si.pCommandBuffers = &cb[1];
  printf("SUBMIT copy\n"); fflush(stdout);
  CK(vkQueueSubmit(q, 1, &si, fe)); CK(vkWaitForFences(d, 1, &fe, VK_TRUE, 2000000000ull));

  if (tmapp) { // tlevels>1: where in the image's memory the level's pixels lie
    VkMappedMemoryRange mm = {VK_STRUCTURE_TYPE_MAPPED_MEMORY_RANGE, .memory = imem[0], .size = VK_WHOLE_SIZE}; CK(vkInvalidateMappedMemoryRanges(d, 1, &mm));
    const uint32_t *w = (const uint32_t *)tmapp; VkDeviceSize a = ~0ull, b = 0; uint32_t n_ = 0;
    for (VkDeviceSize i = 0; i < tmapn / 4; i++) if (w[i] != 0x5a5a5a5a) { if (a == ~0ull) a = i; b = i + 1; n_++; }
    printf("TARGETLEVEL %u of %u: %u words written, 0x%llx to 0x%llx of 0x%llx\n", TLEVEL, TLEVELS, n_, (unsigned long long)(a == ~0ull ? 0 : 4 * a), (unsigned long long)(4 * b), (unsigned long long)tmapn);
  }
  // host=1: the image memory read directly (linear layout from vkGetImageSubresourceLayout) must equal the copy.
  if (HOST && !HALF) {
    void *ip = lin_map; if (!ip) CK(vkMapMemory(d, imem[0], 0, VK_WHOLE_SIZE, 0, &ip)); uint32_t diff = 0;
    for (uint32_t y = 0; y < H; y++) for (uint32_t x = 0; x < W; x++) {
      uint32_t w = *(uint32_t *)((char *)ip + lin_offset + y * lin_pitch + 4 * x);
      if (w != px[y * W + x] && diff++ < 4) printf("DIRECT x=%u y=%u image 0x%08x copy 0x%08x\n", x, y, w, px[y * W + x]);
    }
    printf("DIRECT image memory vs copy: %u of %u pixels differ\n", diff, W * H);
  }

  if (AHBT) { // ahb=1: the shared rows themselves must hold the copied picture
    unsigned char *p; if (ahb_lock(&tgt, 0, &p)) return 1; uint32_t diff = 0, pad = 0; const uint32_t n = tgt.bpp;
    for (uint32_t y = 0; y < H; y++) { const unsigned char *r = p + (size_t)y * tgt.stride * n;
      for (uint32_t x = 0; x < W; x++) diff += memcmp(r + x * n, (char *)bp[1] + ((size_t)y * W + x) * n, n) != 0;
      for (uint32_t k = W * n; k < tgt.stride * n; k++) pad += r[k] != 0x5a; }
    if (ahb_unlock(&tgt)) return 1;
    printf("DIRECT AHardwareBuffer vs copy: %u of %u pixels differ\nPADDING %u of %u bytes changed\n", diff, W * H, pad, (tgt.stride - W) * n * H);
    if (diff) { WRONGPAD = 1; printf("BAD AHardwareBuffer differs from the copy in %u pixels\n", diff); }
  }
  if (HALF) { // RGBA16F colour 0: four halves per pixel, layered expectation in float, one rounding per draw result
    const uint16_t *hp = bp[1]; uint32_t ok = 0, bad = 0, skip = 0, inside = 0, worst = 0;
    float cl[4]; for (int i = 0; i < 4; i++) cl[i] = HAVE_FPRE ? FPRE[i] : cv[READATT].color.float32[i]; // loaded contents or clear
    for (uint32_t y = 0; y < H; y++) for (uint32_t x = 0; x < W; x++) {
      float e[4]; for (int i = 0; i < 4; i++) e[i] = h2f(f2h(cl[i])); int edge = 0, cov = 0;
      int insc = x >= SCX && x < SCX + SCW && y >= SCY && y < SCY + SCH;
      for (uint32_t dr = 0; dr < DRAWS && insc && !CLEARONLY; dr++) {
        int c = coveredp(dr ? POS2 : POS, x + 0.5f, y + 0.5f); if (c < 0) edge = 1; if (c != 1) continue;
        cov = 1; const float *s = dr ? pc2.c : pc.c; float sa = s[3];
        for (int i = 0; i < 4; i++) {
          float r = s[i];
          if (BLEND == 1) r = i < 3 ? s[i] * sa + e[i] * (1 - sa) : s[i] + e[i] * (1 - sa);
          else if (BLEND == 2) r = s[i] + e[i];
          else if (BLEND == 3) r = s[i] + e[i] * (1 - sa);
          else if (BLEND == 7) r = e[i] * (1 - sa);
          else if (BLEND) { printf("half=1: blend=%u not modelled\n", BLEND); return 2; }
          if (!(WMASK >> i & 1)) r = e[i];
          e[i] = h2f(f2h(r)); }
      }
      if (edge) { skip++; continue; }
      inside += cov; uint32_t md = 0; const uint16_t *g = hp + 4 * (y * W + x);
      for (int i = 0; i < 4; i++) { uint16_t w = f2h(e[i]); uint32_t dd = g[i] > w ? g[i] - w : w - g[i]; if (dd > md) md = dd; }
      if (md > worst) worst = md;
      if (md <= TOL) ok++; else if (bad++ < 8) printf("BAD x=%u y=%u got %04x %04x %04x %04x want %04x %04x %04x %04x\n", x, y, g[0], g[1], g[2], g[3], f2h(e[0]), f2h(e[1]), f2h(e[2]), f2h(e[3]));
    }
    printf("PIXEL0 %04x %04x %04x %04x  CENTRE %04x %04x %04x %04x\n", hp[0], hp[1], hp[2], hp[3], hp[4 * (H / 2 * W + W / 2)], hp[4 * (H / 2 * W + W / 2) + 1], hp[4 * (H / 2 * W + W / 2) + 2], hp[4 * (H / 2 * W + W / 2) + 3]);
    printf("MAXDIFF %u half ulps (tol %u)\nRESULT %s ok=%u bad=%u edge=%u covered=%u\n", worst, TOL, bad || WRONGPAD ? "FAIL" : "PASS", ok, bad, skip, inside);
    return bad || WRONGPAD ? 1 : 0;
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
      int edge = 0, cov = 0; uint32_t e = PRELOAD ? codeword(x, y) : HAVE_EXPCLR ? EXPCLR : AFMT[READATT] == 3 ? 0 : CLEAR_WORD; // R,G,B,A word before the target's format swap
      int insc = x >= SCX && x < SCX + SCW && y >= SCY && y < SCY + SCH;
      for (uint32_t dr = 0; dr < DRAWS && insc && !VRATE; dr++) {
        int c = coveredp(dr ? POS2 : POS, x + 0.5f, y + 0.5f);
        if (c < 0) edge = 1;
        if (c != 1) continue;
        cov = 1; uint32_t s = dr ? COLOUR2 : COLOUR;
        if (CHECKTEX == 2) s = sampled(x, y);
        else if (CHECKTEX == 3) { uint32_t l = BASELV + y * VIEWLV / H; s = lvltexel(x * lv(TW, l) / W, y * lv(TH, l) / H, l); }
        else if (CHECKTEX) s = texel_read((uint32_t)((x + 0.5f) * TW / W), (uint32_t)((y + 0.5f) * TH / H));
        if (dr == DRAWS - 1) e = HAVE_EXPECT ? EXPECT : BLEND ? blendw(s, e) : s; else e = HAVE_EXPECT1 ? EXPECT1 : s;
      }
      want = (READATT ? AFMT[READATT] == 1 : BGRA) ? swaprb(e) : e;
      if (rl < 64) row[rl++] = w == (HAVE_EXPCLR ? EXPCLR : AFMT[READATT] == 3 ? 0u : READATT ? (AFMT[READATT] == 1 ? swaprb(CLEAR_WORD) : CLEAR_WORD) : want_clear) ? '.' : w == want ? '#' : '?';
      if (edge) { skip++; continue; }
      inside += cov;
      if (cov) { int k = 0; while (k < 8 && hn[k] && hw[k] != w) k++; if (k < 8) { hw[k] = w; hn[k]++; } }
      uint32_t md = AFMT[READATT] == 4 || AFMT[READATT] == 5 ? maxdiff10(w, want) : maxdiff(w, want); if (md > worst) worst = md;
      if (md <= TOL) ok++; else if (bad++ < 8) printf("BAD x=%u y=%u got 0x%08x want 0x%08x\n", x, y, w, want);
    }
    row[rl] = 0; if (W <= 64 && H <= 64) printf("ROW %3u %s\n", y, row);
  }
  if (NEWOPT) {
    printf("WORDS"); for (int k = 0; k < 8 && hn[k]; k++) printf(" 0x%08x:%u", hw[k], hn[k]);
    printf("\nMAXDIFF %u (tol %u)\n", worst, TOL);
  }
  printf("RESULT %s ok=%u bad=%u edge=%u covered=%u\n", bad || WRONGPAD ? "FAIL" : "PASS", ok, bad, skip, inside);
  return bad || WRONGPAD ? 1 : 0;
}
