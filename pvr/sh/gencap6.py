#!/usr/bin/env python3
"""Capture batch 6 (texture image state + sampler, formats, two textures, pitch, swizzle, blending, several colour
attachments, in-place attachment reads): one captri2 run each, vendor Vulkan driver only. TEXTURE-NOTES section 11.

usage: gencap6.py OUTDIR [--spv] [--list]
    OUTDIR/push/tex/<name>/  shaders (+ .spv with --spv, NDK glslc --target-env=vulkan1.1)
    OUTDIR/jobs.txt          "<name> <mode> <captri2 arguments>" (input of sh/runcap.py, unchanged runner)
    OUTDIR/plan.txt          group, HELD mark, question, prediction, expected word
OUTDIR/push/captri must be captri2 (pvr/captri2.c) and OUTDIR/push/vadump_gfx.so must be vadump2 (pvr/vadump2.c):
runcap.py pushes fixed file names. fulllog_gfx.so is the cap2/cap4 one.

Predictions are written BEFORE any run and must not be edited after the captures. HELD runs: do not look at them
while fitting; predict them from the rule fitted on the others, then compare. Order: plain runs first, the runs that
could upset the driver (ASTC, unnormalised, anisotropy, transient attachments, input attachments) at the end, so a
device-lost stop (runcap stops the batch) loses as little as possible.

Index rule used in the predictions (TEXTURE-NOTES 11.2): texture-state address = 0xf000000000 + 16 * index; the
fragment PDS loads the pair (image index, sampler index) from the descriptor-set memory (0x8000020c00 in cap4).
"""
import math, os, shutil, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE); sys.path.insert(0, os.path.join(HERE, '..', 'tools'))
from gentex import (K, TRI_VERT, FRAG_PC, f32, word, bytes_, unorm_hd, texel, nearest, sample_word, linear_x, blend as blend4,
                    vary_vert, CLEAR)

GLSLC = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/shader-tools/darwin-x86_64/glslc')
HEAD = '#version 450\nlayout(set = 0, binding = 0) uniform sampler2D s;\n'
OUT0 = 'layout(location = 0) out vec4 o;\n'


def frag(body, decl=''): return HEAD + decl + OUT0 + 'void main() { %s }\n' % body
def tc(x, y, tw, th): return ((x + 0.5) / tw, (y + 0.5) / th)
def fbits(x): return struct.unpack('<I', struct.pack('<f', x))[0]
def blend(src, dst, mode, wmask=0xf):
    """Independent blend model (premultiplied etc.), halves down as batch 1."""
    s = [c / 255.0 for c in bytes_(src)]; d = [c / 255.0 for c in bytes_(dst)]; sa, da = s[3], d[3]; k = (0.25, 0.5, 0.75, 1.0)
    if mode in (1, 2): return blend4(src, dst, mode) if wmask == 0xf else None
    r = []
    for i in range(4):
        if mode == 3: x = s[i] + d[i] * (1 - sa)
        elif mode == 4: x = s[i] * s[i] + d[i] * (1 - s[i]) if i < 3 else s[i]
        elif mode == 5: x = s[i] * da if i < 3 else s[i]
        elif mode == 6: x = s[i] * k[i] + d[i] * (1 - k[i])
        else: x = s[i]
        r.append(unorm_hd(min(1.0, x)) if wmask >> i & 1 else bytes_(dst)[i])
    return word(r)


def swz(w, sw):
    b = bytes_(w); m = {'r': b[0], 'g': b[1], 'b': b[2], 'a': b[3], '0': 0, '1': 255}
    return word([m[c] for c in sw])


R = []


def run(name, group, args, fr, q, p, expect=None, vert=None, mode='va', held=False):
    assert len(R) < 80
    R.append(dict(name=name, group=group, args=args, frag=fr, vert=vert or ('tri.vert', TRI_VERT), expect=expect, held=held, mode=mode, q=q, p=p))


G4 = 'tex=1 texw=4 texh=4 pattern=grad'
u0, v0 = tc(1, 2, 4, 4); E0 = sample_word(u0, v0, 4, 4)
BASE = frag('o = texture(s, vec2(%r, %r));' % (u0, v0))
IS = '0xf000010020 (image index 0x1002)'; SS = '0xf04000ffe0 (sampler index 0x04000ffe)'

# --- K: controls -----------------------------------------------------------------------------------------------------
run('k00_base', 'K-ctrl', G4, BASE, 'vadump2 sees the texture-state pages: t00 repeated',
    '.va.ta3d holds two 0x8000000000000000-flagged records at 0xf000010000 and 0xf04000f000; %s = 18060299 00000c00 <tex VA lo> 400000<VA hi> '
    '(4x4, layout bits 0-2 = 1 twiddled, format 0x0299 = the RGBA8 render-target code); %s = 00000fff 00000000 00000002 00000000; '
    '0xf04000fff0 = fe000fff 0124801f 0 0; descriptor memory 0x8000020c00 = 00001002 04000ffe' % (IS, SS), expect=E0)
run('k00L_base', 'K-ctrl', G4, BASE, 'k00 in fulllog mode: cross-check vadump2 against the CPU-mapping dump',
    'the two image_state pages have the same words as k00 (k00 addresses may differ by allocation order only)', expect=E0, mode='log')
run('k01_flat', 'K-ctrl', 'colour=0x%08x' % K, FRAG_PC, 'no texture: which texture-state entries exist without any VkImageView of ours',
    'the 0xf04000f000 page holds 0xfff (driver texelFetch sampler) only, no 0xffe; the 0xf000010000 page holds the +0 entry only (no 0x1002)', expect=K)
run('k02_linhost', 'K-ctrl', G4 + ' textiling=linear texhost=1', BASE, 't07 again: the state of a CPU-written linear texture (our M6 path)',
    '%s: layout bits 0-2 = 4 (linear), (rowPitch/4 - 1) = 3 << 14 in +0xc, VA of the host image; no upload state at 0xf040011000' % IS, expect=E0)

# --- S: sampler, one setting at a time ---------------------------------------------------------------------------------
u8 = 2 / 4
run('s01_magl', 'S-samp', G4 + ' magf=linear tol=1', frag('o = texture(s, vec2(%r, %r));' % (u8, v0)), 'mag filter linear alone',
    'only %s word +0 changes, 1 bit above bit 11 (low 12 bits 0xfff = LOD clamp); image state unchanged; picture = mean of texels (1,2),(2,2)' % SS,
    expect=linear_x(u8, v0, 4, 4))
run('s02_minl', 'S-samp', G4 + ' minf=linear', BASE, 'min filter linear alone (picture still nearest: magnification)',
    'one other bit of %s word +0 than s01' % SS, expect=E0)
run('s03_mipl', 'S-samp', G4 + ' mipmode=linear', BASE, 'mipmap mode linear (one level)',
    'a third filter bit, or no change at all (vendor folds it away for maxLod 0)', expect=E0)
uvm = (1 + 1.5 / 4, v0)
run('s04_mirU', 'S-samp', G4 + ' addru=1 addrv=0', frag('o = texture(s, vec2(%r, %r));' % uvm), 'address mode U mirrored, V repeat',
    'a 3-bit U field in %s changes 0 -> 1, V field stays 0' % SS, expect=sample_word(uvm[0], uvm[1], 4, 4, addr=1))
uvc = (u0, 1 + 1.5 / 4)
run('s05_clV', 'S-samp', G4 + ' addru=0 addrv=2', frag('o = texture(s, vec2(%r, %r));' % uvc), 'address mode V clamp, U repeat',
    'the V field (next to the U field) = clamp code', expect=sample_word(uvc[0], uvc[1], 4, 4, addr=2))
run('s06_clUV', 'S-samp', G4 + ' addr=2', frag('o = texture(s, vec2(%r, %r));' % uvm), 'both clamp: U+V fields together',
    'U and V fields = s05 code each', expect=sample_word(uvm[0], uvm[1], 4, 4, addr=2), held=True)
run('s07_bow', 'S-samp', G4 + ' addr=3 border=ow', frag('o = texture(s, vec2(%r, %r));' % uvm), 'clamp to border, opaque white',
    'border code in both fields; border colour = an index or 2-bit enum (word +8 = 2 in k00 is the border field [guess])', expect=0xffffffff)
run('s08_btb', 'S-samp', G4 + ' addr=3 border=tb', frag('o = texture(s, vec2(%r, %r));' % uvm), 'border transparent black',
    'only the border-colour field differs from s07 (value 0)', expect=0x00000000)
run('s09_bob', 'S-samp', G4 + ' addr=3 border=ob', frag('o = texture(s, vec2(%r, %r));' % uvm), 'border opaque black',
    'border field 1 (tb 0, ob 1, ow 2)', expect=0xff000000, held=True)
run('s10_bias1', 'S-samp', G4 + ' lodbias=1.0', BASE, 'sampler mipLodBias 1.0 (one level: picture unchanged)',
    'a signed fixed-point bias field (1.0 = 0x100 at 8 fractional bits [guess]) in word +4 or +8 of %s' % SS, expect=E0)
run('s11_biasn', 'S-samp', G4 + ' lodbias=-2.5', BASE, 'negative bias: sign and scale of the bias field',
    'two\'s complement of 2.5 in the s10 field (-0x280 at 8 fractional bits)', expect=E0, held=True)
run('s12_maxlod', 'S-samp', G4 + ' maxlod=4.0', BASE, 'maxLod 4 (image has one level)',
    'the low 12 bits 0xfff of word +0 are the LOD clamp (min/max) and change, or the driver clamps to the level count (no change)', expect=E0)
# shader-side LOD bias / offset / explicit LOD (Metal sample with bias / level / offset)
run('s13_shbias', 'S-samp', G4, frag('o = texture(s, vec2(%r, %r), 1.0);' % (u0, v0)), 'shader LOD bias (texture(s, uv, bias)) = Metal bias(1)',
    'sample group gains a bias source (one more register/immediate) and a mode bit; sampler words unchanged', expect=E0)
run('s14_lod0', 'S-samp', G4, frag('o = textureLod(s, vec2(%r, %r), 0.0);' % (u0, v0)), 'explicit LOD 0 = Metal level(0)',
    'sample group: LOD-replace mode bit, a zero LOD source', expect=E0)
run('s15_off', 'S-samp', G4, frag('o = textureOffset(s, vec2(%r, %r), ivec2(1, 0));' % (u0, v0)), 'texel offset (1, 0) = Metal offset',
    'sample group gains an offset field (two 4-bit signed values or an extra source word); picture texel (2, 2)', expect=sample_word(u0 + 0.25, v0, 4, 4))
run('s16_offn', 'S-samp', G4, frag('o = textureOffset(s, vec2(%r, %r), ivec2(-1, 2));' % (u0, v0)), 'negative/other offset: field layout',
    'the s15 field with -1 and 2 (repeat wraps to texel (0, 0))', expect=sample_word(u0 - 0.25, v0 + 0.5, 4, 4), held=True)
run('s17_biasoff', 'S-samp', G4, frag('o = textureOffset(s, vec2(%r, %r), ivec2(1, 0), 1.0);' % (u0, v0)), 'bias and offset together (iOS: both)',
    's13 bias bits + s15 offset bits, nothing else', expect=sample_word(u0 + 0.25, v0, 4, 4))

# --- F: formats ------------------------------------------------------------------------------------------------------
run('f01_bgra', 'F-fmt', G4 + ' texfmt=bgra8', BASE, 'BGRA8 texture (iOS c0 format): format or swizzle field of the image state',
    '%s: format low bits as the BGRA8 target state (0x0299 -> 0x2219 like bl05) or a swizzle field in +0x10' % IS, expect=E0)
run('f02_r8', 'F-fmt', G4 + ' texfmt=r8', BASE, 'R8: format code and the G,B,A = 0,0,1 source',
    'format bits 18-19 clear as in the 7.1 upload state, plus a format code change in the low bits', expect=sample_word(u0, v0, 4, 4, fmt='r8'))
run('f03_a8', 'F-fmt', G4 + ' texfmt=a8', BASE, 'A8 as R8 + swizzle 0,0,0,R (Metal A8Unorm)',
    'f02 format + a 4x3-bit swizzle field (R->0, G->0, B->0, A->R) in the image state', expect=swz(sample_word(u0, v0, 4, 4, fmt='r8'), '000r'))
run('f04_h4', 'F-fmt', G4 + ' texfmt=rgba16f tol=1', BASE, 'RGBA16Float texture',
    'new format code; 8 bytes per texel (allocation 0x1000 still); same size fields', expect=E0)
run('f05_r8lin', 'F-fmt', G4 + ' texfmt=r8 textiling=linear texhost=1', BASE, 'R8 linear host-written: pitch field for 1-byte texels',
    'layout 4, pitch field = rowPitch/4 - 1 or rowPitch - 1 (TEXLAYOUT gives rowPitch)', expect=sample_word(u0, v0, 4, 4, fmt='r8'))

# --- Z: sizes --------------------------------------------------------------------------------------------------------
for name, w, h, x, y, held in [('z01_w8', 8, 4, 5, 1, False), ('z02_h8', 4, 8, 1, 5, False), ('z03_npot', 5, 3, 3, 2, False),
                                ('z04_64', 64, 64, 37, 5, False), ('z05_1x1', 1, 1, 0, 0, False), ('z06_100x7', 100, 7, 77, 4, True)]:
    u, v = tc(x, y, w, h)
    run(name, 'Z-size', 'tex=1 texw=%d texh=%d pattern=grad' % (w, h), frag('o = texture(s, vec2(%r, %r));' % (u, v)), 'size %dx%d in the sampling state' % (w, h),
        '%s: (W-1) at bits 27-40 = %d, (H-1) at bits 42-55 = %d, layout twiddled (1)%s' % (IS, w - 1, h - 1, '; 1x1: layout 1 too' if w == 1 else ''),
        expect=sample_word(u, v, w, h), held=held)

# --- P: pitch ----------------------------------------------------------------------------------------------------------
for name, a, w, held, q in [('p01_lin5', 'textiling=linear texhost=1', 5, False, 'linear RGBA8 5 wide: rowPitch vs W*4'),
                            ('p02_lin100', 'textiling=linear texhost=1', 100, False, 'linear RGBA8 100 wide (Metal 256-byte row rule?)'),
                            ('p03_r8w5', 'texfmt=r8 textiling=linear texhost=1', 5, False, 'linear R8 5 wide: padded rows likely'),
                            ('p04_r8w3', 'texfmt=r8 textiling=linear texhost=1', 3, True, 'linear R8 3 wide (from the p03 rule)'),
                            ('p05_uprow', 'uprow=8', 5, False, 'upload staging row length 8 for a 5-wide texture (TQ source pitch, not the texture)')]:
    u, v = tc(w - 2, 1, w, 4); fmt = 'r8' if 'r8' in a else 'rgba8'
    run(name, 'P-pitch', 'tex=1 texw=%d texh=4 pattern=grad %s' % (w, a), frag('o = texture(s, vec2(%r, %r));' % (u, v)), q,
        'pitch field in +0xc = rowPitch/4 - 1 from TEXLAYOUT (not W); W-1 field = %d' % (w - 1) if 'uprow' not in a else
        'sampling state equal to a 5x4 optimal texture; only the upload TDM stream carries 8 * 4 bytes as the source stride ($VADUMP.pre)',
        expect=sample_word(u, v, w, 4, fmt=fmt), held=held)

# --- W: swizzle ------------------------------------------------------------------------------------------------------
for name, sw, extra, held in [('w01_bgra', 'bgra', '', False), ('w02_rrr1', 'rrr1', '', False), ('w03_1rgb', '1rgb', '', True), ('w04_fmtsw', 'bgra', ' texfmt=bgra8', False)]:
    run(name, 'W-swz', G4 + ' swz=' + sw + extra, BASE, 'view swizzle %s%s' % (sw, extra),
        'a swizzle field (4 x 3 bits, codes r g b a 0 1) in the image state; w04: field composes with the BGRA format' if not held else 'from the w01/w02 field codes',
        expect=swz(E0, sw), held=held)

# --- T: two textures -------------------------------------------------------------------------------------------------
H2 = HEAD + 'layout(set = 0, binding = 1) uniform sampler2D s2;\n' + OUT0
C2 = 0xff20c040
def two(e1, e2): b1, b2 = bytes_(e1), bytes_(e2); return word([b1[0], b1[1], b2[2], b2[3]])
F2 = H2 + 'void main() { o = vec4(texture(s, vec2(%r, %r)).rg, texture(s2, vec2(0.5)).ba); }\n' % (u0, v0)
run('x01_two', 'T-two', G4 + ' tex2=1', F2, 'two textures, two samplers: how the index pairs step per binding',
    'descriptor memory: 00001002 04000ffe 00001004 04000ffd (image entries 32 bytes ascending, samplers 16 bytes descending); PDS DMAs 4 words',
    expect=two(E0, C2))
run('x02_shared', 'T-two', G4 + ' tex2=2', F2, 'two textures sharing one VkSampler',
    'both pairs carry the same sampler index 0x04000ffe (one sampler entry, no copy per binding)', expect=two(E0, C2))
run('x03_size', 'T-two', G4 + ' tex2=1 tex2w=8 tex2h=8', F2, 'second texture of another size',
    'x01 with the second image state size fields 7/7 only', expect=two(E0, C2), held=True)
run('x04_only2', 'T-two', G4 + ' tex2=1', H2 + 'void main() { o = texture(s2, vec2(0.5)); }\n', 'only binding 1 used by the shader',
    'PDS loads only the second pair (from descriptor offset 8); the first texture state still exists', expect=C2)
u1, v1 = tc(3, 0, 4, 4)
run('x05_twice', 'T-two', G4, frag('o = vec4(texture(s, vec2(%r, %r)).rg, texture(s, vec2(%r, %r)).ba);' % (u0, v0, u1, v1)),
    'one texture sampled twice: one state pair, two sample groups', 'one DMA pair, two sample groups with the same state registers',
    expect=two(E0, sample_word(u1, v1, 4, 4)))

# --- B: blending -----------------------------------------------------------------------------------------------------
PM = 0x80602010   # premultiplied source (rgb <= a)
run('b01_pm', 'B-blend', 'blend=3 tol=1 colour=0x%08x' % PM, FRAG_PC, 'premultiplied over (one, one-minus-src-alpha), iOS mode',
    'per-pixel tile-write group like bl00 (`xxb234aa 80010032`) with other factor bits; ISPA bit 25', expect=blend(PM, CLEAR, 3))
run('b02_pmbgra', 'B-blend', 'blend=3 tol=1 format=bgra8 colour=0x%08x' % PM, FRAG_PC, 'premultiplied into BGRA8 (iOS c0)',
    'blend word equal to b01; target state BGRA bits as bl05', expect=blend(PM, CLEAR, 3))
run('b03_pmtwo', 'B-blend', 'blend=3 tol=1 draws=2 pos=2 colour=0xff20c040 pos2=0 colour2=0x80402000', FRAG_PC, 'opaque wallpaper then premultiplied icon',
    'bl04 structure with the b01 blend word', expect=blend(0x80402000, 0xff20c040, 3))
run('b04_srccol', 'B-blend', 'blend=4 tol=1 colour=0xc080ff40', FRAG_PC, 'factors SRC_COLOR / ONE_MINUS_SRC_COLOR (alpha ONE/ZERO)',
    'only the factor fields of the aa word change against b01', expect=blend(0xc080ff40, CLEAR, 4))
run('b05_dsta', 'B-blend', 'blend=5 tol=1 colour=0xc080ff40', FRAG_PC, 'DST_ALPHA / ZERO', 'factor fields: dst-alpha code, zero code', expect=blend(0xc080ff40, CLEAR, 5))
run('b06_const', 'B-blend', 'blend=6 tol=1 colour=0xc080ff40', FRAG_PC, 'constant colour factors (0.25, 0.5, 0.75, 1)',
    'factor code "constant" + the constant colour as 4 x 8-bit or 4 x f16 in PDS/USC constants', expect=blend(0xc080ff40, CLEAR, 6))
run('b07_wmask', 'B-blend', 'wmask=7 colour=0x%08x' % K, FRAG_PC, 'colour write mask RGB (no blending)',
    'a 4-bit mask in the tile-write group or the target state; alpha keeps the clear 0xff', expect=blend(K, CLEAR, 0, 7))
run('b08_pmmask', 'B-blend', 'blend=3 tol=1 wmask=14 colour=0x%08x' % PM, FRAG_PC, 'premultiplied with mask GBA',
    'b01 word + the b07 mask field', expect=blend(PM, CLEAR, 3, 14), held=True)
T80 = 'tex=1 texw=1 texh=1 pattern=solid texcol=0x80402010'
run('b09_pmtex', 'B-blend', T80 + ' blend=3 tol=1', frag('o = texture(s, vec2(0.5));'), 'premultiplied blend of a texture sample (iOS images)',
    'sample group then the b01 tile-write group', expect=blend(0x80402010, CLEAR, 3), held=True)

# --- A: several colour attachments (iOS: c0 BGRA8, c1 RGBA16Float, c2 R32Float) --------------------------------------
IOS = 'natt=3 attfmts=rgba16f,r32f format=bgra8'
M3 = ('#version 450\nlayout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\nlayout(location = 0) out vec4 o;\n'
      'layout(location = 1) out vec4 o1;\nlayout(location = 2) out float o2;\n')
run('a01_two', 'A-att', 'natt=2 attfmts=rgba16f colour=0x%08x' % K,
    M3.replace('layout(location = 2) out float o2;\n', '') + 'void main() { o = p.c; o1 = vec4(0.25, 0.5, 0.75, 1.0); }\n',
    'two outputs (RGBA8 + RGBA16F)', 'second target state block (format code for RGBA16F, 8 bytes/pixel) and a second tile-write group', expect=K)
run('a02_ios0', 'A-att', IOS + ' colour=0x%08x' % K, M3 + 'void main() { o = p.c; o1 = vec4(0.25, 0.5, 0.75, 1.0); o2 = 0.75; }\n',
    'iOS layout, all three written, read c0', 'three target states, three tile-write groups (R32F: 32-bit write)', expect=K)
run('a03_ios2', 'A-att', IOS + ' readatt=2 colour=0x%08x' % K, M3 + 'void main() { o = p.c; o1 = vec4(0.25, 0.5, 0.75, 1.0); o2 = 0.75; }\n',
    'same render, R32F attachment read back', 'render words equal to a02; covered words = float bits of 0.75', expect=fbits(0.75))
run('a04_c2only', 'A-att', IOS + ' readatt=2 colour=0x%08x' % K, M3 + 'void main() { o2 = 0.5; }\n', 'only c2 written (iOS path_clear)',
    'one tile-write group (to c2); c0/c1 keep the clear', expect=fbits(0.5))
run('a05_iosbl', 'A-att', IOS + ' blend=3 tol=1 colour=0x%08x' % PM, M3 + 'void main() { o = p.c; o1 = vec4(0.25, 0.5, 0.75, 1.0); o2 = 0.75; }\n',
    'premultiplied blend with three attachments', 'blend word on each tile-write group (R32F blend: float add)', expect=blend(PM, CLEAR, 3))
run('a06_tr', 'A-att', IOS + ' transient=1 colour=0x%08x' % K, M3 + 'void main() { o = p.c; o1 = vec4(0.25, 0.5, 0.75, 1.0); o2 = 0.75; }\n',
    'c1, c2 transient + lazily allocated (memoryless)', 'no end-of-tile store for c1/c2 (fewer PBE words); no or a lazily backed allocation', expect=K)
run('a07_tr2', 'A-att', 'natt=2 attfmts=r32f transient=1 colour=0x%08x' % K, M3.replace('layout(location = 2) out float o2;\n', '').replace('out vec4 o1', 'out float o1') +
    'void main() { o = p.c; o1 = 0.75; }\n', 'one transient R32F', 'from a06: one state block without store', expect=K, held=True)

# --- I: in-place attachment reads (input attachment of the attachment being written) -----------------------------------
IN = 'layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput ip;\n'
PCD = 'layout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\n'
NT = '#version 450\n' + PCD + IN + OUT0
CLB = bytes_(CLEAR)
run('i01_swz', 'I-inatt', 'inatt=1 pos=2 colour=0x%08x' % K, NT + 'void main() { o = subpassLoad(ip).bgra; }\n', 'read the current pixel, swizzle',
    'per-pixel program reads the tile colour (output register as a source, the bl00 implicit read made explicit) then the tile-write group',
    expect=swz(CLEAR, 'bgra'))
run('i02_mix', 'I-inatt', 'inatt=1 pos=2 tol=1 colour=0x%08x' % K, NT + 'void main() { o = subpassLoad(ip) * 0.5 + p.c * 0.5; }\n', 'read and combine with a colour',
    'i01 read + fmad groups', expect=word([unorm_hd(CLB[i] / 255 * 0.5 + bytes_(K)[i] / 255 * 0.5) for i in range(4)]))
run('i03_two', 'I-inatt', 'inatt=1 draws=2 pos=2 pos2=0 expect1=0xff000040 colour=0x%08x' % K, NT + 'void main() { vec4 d = subpassLoad(ip); o = vec4(d.b, d.r, d.g, 1.0); }\n',
    'two draws reading each other (BY_REGION barrier): rotate twice', 'two draw blocks, same program; barrier = no extra kick (tile-local)',
    expect=0xff004000)
run('i04_c2', 'I-inatt', IOS + ' inatt=1 inattk=2 readatt=2 colour=0x%08x' % K,
    '#version 450\n' + IN + 'layout(location = 2) out float o2;\nvoid main() { o2 = subpassLoad(ip).r + 0.5; }\n',
    'in-place read of the R32F attachment (iOS [[color(2)]])', 'tile read of a 32-bit float register, fadd, 32-bit tile write', expect=fbits(0.5))
run('i05_bgra', 'I-inatt', 'inatt=1 pos=2 tol=1 format=bgra8 colour=0x%08x' % K, NT + 'void main() { o = subpassLoad(ip) * 0.5 + p.c * 0.5; }\n',
    'i02 on a BGRA8 target', 'i02 code; the read is in RGBA order (format swap in the PBE)', expect=word([unorm_hd(CLB[i] / 255 * 0.5 + bytes_(K)[i] / 255 * 0.5) for i in range(4)]), held=True)
run('i06_tex', 'I-inatt', G4 + ' inatt=1 pos=2 tol=1', HEAD + IN + OUT0 + 'void main() { o = texture(s, vec2(%r, %r)) * 0.5 + subpassLoad(ip) * 0.5; }\n' % (u0, v0),
    'texture and in-place read in one shader', 'descriptor memory: image/sampler pair + the input attachment image index (another 0xf00001xxxx entry)',
    expect=word([unorm_hd(bytes_(E0)[i] / 255 * 0.5 + CLB[i] / 255 * 0.5) for i in range(4)]))

# --- risky: ASTC, unnormalised, anisotropy (last) ----------------------------------------------------------------------
def astc_word(u, v, w, h):
    x, y = nearest(u, v, w, h); return texel(x // 4, y // 4)
ua, va_ = tc(9, 5, 16, 16)
run('r01_astc', 'F-fmt', 'tex=1 texw=16 texh=16 pattern=grad texfmt=astc', frag('o = texture(s, vec2(%r, %r));' % (ua, va_)), 'ASTC 4x4 LDR texture (iOS)',
    'compressed format code; sizes in texels (15/15); twiddled block order', expect=astc_word(ua, va_, 16, 16))
ub, vb = tc(5, 6, 8, 8)
run('r02_astc8', 'F-fmt', 'tex=1 texw=8 texh=8 pattern=grad texfmt=astc', frag('o = texture(s, vec2(%r, %r));' % (ub, vb)), 'ASTC 8x8: size rule for blocks',
    'r01 format code, sizes 7/7', expect=astc_word(ub, vb, 8, 8), held=True)
run('r03_unnorm', 'S-samp', G4 + ' unnorm=1 addr=2', frag('o = textureLod(s, vec2(1.5, 2.5), 0.0);'), 'unnormalised coordinates (Metal coord::pixel)',
    'one sampler bit (non-normalised); sample group unchanged or one bit', expect=sample_word(u0, v0, 4, 4))
run('r04_aniso', 'S-samp', G4 + ' aniso=4', BASE, 'anisotropy 4 (picture unchanged at magnification)',
    'a max-anisotropy field (log2 = 2) in the sampler', expect=E0)


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    assert len(R) <= 80 and len({r['name'] for r in R}) == len(R)
    lines = []
    for r in R:
        e = r['expect']
        args = r['args'] + ('' if e is None or 'expect=' in r['args'].replace('expect1=', '') else ' expect=0x%08x' % e)
        r['full'] = args
        lines.append('%-12s %-9s %-4s %s %s\n    args: %s\n    Q: %s\n    predict: %s' % (
            r['name'], r['group'], r['mode'], 'HELD' if r['held'] else '    ', 'expect=%08x' % e if e is not None else 'expect=-', args, r['q'], r['p']))
    groups = {}
    for r in R: groups[r['group']] = groups.get(r['group'], 0) + 1
    summ = '%d runs: %s; held out %d' % (len(R), ', '.join('%s %d' % kv for kv in groups.items()), sum(r['held'] for r in R))
    if a[0] == '--list': print('\n'.join(lines)); print(summ); return 0
    out = os.path.abspath(a[0]); spv = '--spv' in a
    td = os.path.join(out, 'push', 'tex'); os.makedirs(td, exist_ok=True); bad = 0
    with open(os.path.join(out, 'jobs.txt'), 'w') as j:
        for r in R:
            d = os.path.join(td, r['name'])
            if os.path.isdir(d): shutil.rmtree(d)
            os.makedirs(d)
            vn, vsrc = r['vert']
            for fn, src, st in ((vn, vsrc, 'vert'), ('tri.frag', r['frag'], 'frag')):
                open(os.path.join(d, fn), 'w').write(src)
                if spv:
                    p = subprocess.run([GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')],
                                       capture_output=True, text=True)
                    if p.returncode: bad += 1; print('COMPILE FAIL', r['name'], fn, p.stderr.strip())
            j.write('%s %s %s dir=tex/%s\n' % (r['name'], r['mode'], r['full'], r['name']))
    open(os.path.join(out, 'plan.txt'), 'w').write(__doc__ + '\n' + '\n'.join(lines) + '\n' + summ + '\n')
    print(summ); print('%d compile failures' % bad if spv else 'no SPIR-V (--spv not given)')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
