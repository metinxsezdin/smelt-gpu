#!/usr/bin/env python3
"""Capture batch 4 (textures, blending, scissor, several draws, index buffers, vertex formats): one captri run each.

usage: gentex.py OUTDIR [--spv] [--list]
    OUTDIR/push/tex/<name>/   shaders (+ .spv with --spv; host glslc from tools/paths.py, --target-env=vulkan1.1)
    OUTDIR/jobs.txt           one line per run: "<name> <mode> <captri arguments>" (input of sh/runcap.py)
    OUTDIR/plan.txt           the table: group, held-out mark, question, prediction, expected pixel word
    --list prints the table only (writes nothing).

Every run is ONE captri run (pvr/captri.c, batch-4 options), mode "va" (LD_PRELOAD vadump_gfx.so, dump at the render
kick 130.10 to o/<name>.va.ta3d) unless the table says "log" (fulllog_gfx.so: bridge calls + dump, o/<name>.log/.map).
Predictions are written here BEFORE any run and must not be edited after the captures; score them in TEXTURE-NOTES.md.
Runs marked HELD are held out: do not look at them while fitting a rule; predict them from the rule, then compare.

Expected words are computed here, independently of captri.c's own model, from the pattern formula and the sample
coordinate in the shader, and passed as expect= (captri checks covered pixels against it). check=tex runs have a
per-pixel expectation (captri computes texel(x*tw/W, y*th/H)); the same mapping is re-derived in check_tex_model() below.
Words are 0xAABBGGRR (R in the low byte), as in captri.
"""
import os, shutil, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, '..', 'tools'))
sys.path.insert(0, HERE)

K = 0xc3965a21                                  # push colour / 1x1 texel of genfrag batch 2
TRI_VERT = open(os.path.join(HERE, 'tri.vert')).read()
FRAG_PC = ('#version 450\nlayout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\n'
           'layout(location = 0) out vec4 o;\nvoid main() { o = p.c; }\n')
TEXHEAD = '#version 450\nlayout(set = 0, binding = 0) uniform sampler2D s;\nlayout(location = 0) out vec4 o;\n'


def f32(x): return struct.unpack('<f', struct.pack('<f', x))[0]


def word(b): return b[0] | b[1] << 8 | b[2] << 16 | b[3] << 24


def bytes_(w): return [(w >> 8 * i) & 255 for i in range(4)]


def unorm_hd(x):
    """unorm8 as measured in batch 1 (ISA-FRAG-NOTES): x*255 in f32, halves rounded down."""
    import math
    y = f32(min(1.0, max(0.0, x)) * 255.0)
    return max(0, min(255, math.ceil(y - 0.5)))


def texel(x, y, pat='grad', col=K):
    """The known texel pattern (same definition as captri.c's comment, re-implemented here)."""
    if pat == 'solid': return col
    return word([(16 + 32 * x) & 255, (16 + 32 * y) & 255, (8 * x + 3 * y + 64) & 255, 255])


def as_read(w, fmt):
    return (w & 0xff) | 0xff000000 if fmt == 'r8' else w


def nearest(u, v, tw, th, addr=0):
    """Texel index for normalised (u, v), nearest filter, Vulkan address modes (0 repeat, 1 mirror, 2 clamp, 3 border)."""
    import math
    def one(c, n):
        if addr == 0: c = c - math.floor(c)
        elif addr == 1:
            t = c - 2 * math.floor(c / 2)
            c = 2 - t if t >= 1 else t
        elif addr == 3 and not (0 <= c < 1): return None
        i = int(math.floor(c * n)); return max(0, min(n - 1, i))
    x, y = one(u, tw), one(v, th)
    return None if x is None or y is None else (x, y)


def sample_word(u, v, tw, th, addr=0, fmt='rgba8', pat='grad', col=K):
    p = nearest(u, v, tw, th, addr)
    if p is None: return 0xffffffff        # border: opaque white
    return as_read(texel(p[0], p[1], pat, col), fmt)


def linear_x(u, v, tw, th, pat='grad'):
    """Bilinear sample in x only (v at a texel centre): exact halfway between two texels -> mean (exact here)."""
    import math
    cx = u * tw - 0.5; x0 = int(math.floor(cx)); fx = cx - x0; y = int(math.floor(v * th))
    a, b = bytes_(texel(x0, y, pat)), bytes_(texel(x0 + 1, y, pat))
    return word([unorm_hd((a[i] * (1 - fx) + b[i] * fx) / 255.0) for i in range(4)])


def blend(src, dst, mode):
    s = [c / 255.0 for c in bytes_(src)]; d = [c / 255.0 for c in bytes_(dst)]; sa = s[3]
    if mode == 1: r = [s[i] * sa + d[i] * (1 - sa) for i in range(3)] + [s[3] + d[3] * (1 - sa)]
    else: r = [s[i] + d[i] for i in range(4)]
    return word([unorm_hd(min(1.0, x)) for x in r])


CLEAR = 0xff400000


def tex_frag(body): return TEXHEAD + 'void main() { %s }\n' % body


def coord_frag(u, v, extra=''): return tex_frag('o = texture(s, vec2(%r, %r))%s;' % (u, v, extra))


VARY_VERT = TRI_VERT.replace('void main() {', 'layout(location = 0) out vec4 v0;\nvoid main() {', 1).replace(
    '  gl_Position = vec4(c.x, y, 0.5, 1.0);', '  gl_Position = vec4(c.x, y, 0.5, 1.0);\n  v0 = @EXPR@;', 1)
VC = (33 / 255, 90 / 255, 150 / 255, 195 / 255)


def vary_vert(expr): return VARY_VERT.replace('@EXPR@', expr)


# ---------------------------------------------------------------------------------------------------------------
# The runs. Each: name, group, mode, captri args (without dir=), vertex (file name, source), fragment source,
# expected word (None: check=tex or nothing drawn), held-out?, question, prediction.
R = []


def run(name, group, args, frag, question, predict, expect=None, vert=None, mode='va', held=False):
    R.append(dict(name=name, group=group, args=args, frag=frag, vert=vert or ('tri.vert', TRI_VERT), expect=expect,
                  held=held, mode=mode, q=question, p=predict))


# --- A. genfrag batch-2 texture variants b34-b38 (1x1 RGBA8 texel c3965a21, nearest, repeat) ---
T1 = 'tex=1 texw=1 texh=1 pattern=solid texcol=0x%08x' % K
c = [f32(b / 255.0) for b in bytes_(K)]
run('b34_tex_k', 'A-frag', T1, tex_frag('o = texture(s, vec2(0.5));'),
    'sample at a constant coordinate: the USC sample instruction and the fragment PDS words that load texture + sampler state',
    'fragment PDS gains a DOUTD of the image state (2 x 64-bit, same layout as the 0xf040031000 copy-source state: +0 bits 0-2 = 1 '
    'twiddled, size 0 at bits 27-40/42-55) and of a sampler word set; USC: one sample group, then the 4 output groups of f00',
    expect=K)
run('b35_fetch', 'A-frag', T1, tex_frag('o = texelFetch(s, ivec2(0), 0);'),
    'texelFetch (integer coordinate, no sampler use): another sample form or the same one with a flag',
    'same image state as b34; sample group differs in a few bits (integer coords / no filtering); sampler words may stay loaded', expect=K)
run('b36_tex_v', 'A-frag', T1, tex_frag('o = texture(s, v0.xy);').replace('layout(location = 0) out', 'layout(location = 0) in vec4 v0;\nlayout(location = 0) out'),
    'sample at an interpolated coordinate: iterator feeding the sample (DOUTI-like word into the sample source)',
    'b34 plus the varying iterator of b24; sample source reads the iterated registers instead of an immediate', expect=K,
    vert=('tri.vert', vary_vert('vec4(%r, %r, %r, %r)' % VC)))
run('b37_tex_mul', 'A-frag', T1, coord_frag(0.5, 0.5, ' * 0.5'),
    'sample result into an fmul (f09 form) ', 'b34 + the f09 fmul groups reading the sample destination; rounding halves down',
    expect=word([unorm_hd(x * 0.5) for x in c]))
run('b38_tex_sw', 'A-frag', T1, coord_frag(0.5, 0.5, '.wzyx'),
    'swizzle of a sample result: in the sample word (dest mask/order) or in the output groups',
    'output group source fields permuted as in f03-style swizzles; sample group identical to b34', expect=word(bytes_(K)[::-1]))

# --- B. genvert v07-v13, v19 (questions and predictions are genvert.py's, written there before any run) ---
import genvert
VARGS = {'v07_vec3': 'vb=1 vcomp=3', 'v08_vec4': 'vb=1 vcomp=4', 'v09_loc1': 'vb=1 vloc=1', 'v10_off8': 'vb=1 vstride=16 voff=8',
         'v11_two': 'vb=1 vattr2=1', 'v12_bind2': 'vb=1 vattr2=2', 'v13_inst': 'vb=1 vrate=1', 'v19_pc': 'pc3=1'}
for n, a in VARGS.items():
    prio, vb, decl, body, fk, need, q, pred = genvert.V[n]
    frag = genvert.frag_src(fk)
    if n == 'v19_pc': frag = frag.replace('offset = 32', 'offset = 48')   # captri pc3=1 moves the fragment range to 48
    run(n, 'B-vert', a + ' colour=0x%08x' % K, frag, q, pred + (' (nothing drawn: captri checks all clear)' if n == 'v13_inst' else ''),
        expect=None if n == 'v13_inst' else K, vert=('tri_vb.vert' if vb else 'tri.vert', genvert.body_src(vb, decl, body)),
        held=n in ('v09_loc1',))

# --- C. texture image state and sampler words: 4x4 grad unless stated; sample at a texel centre ---
def tc(x, y, tw, th): return ((x + 0.5) / tw, (y + 0.5) / th)
G4 = 'tex=1 texw=4 texh=4 pattern=grad'
u, v = tc(1, 2, 4, 4)
run('t00_base', 'C-tex', G4, coord_frag(u, v),
    'texture baseline 4x4 RGBA8 optimal nearest: image state size field, image VA in the state or FBC, sampler word set',
    'image state like 0xf040031000: low word f80c0b61-like with bits 0-2 = 1, size W-1 = 3 at bits 27-40, H-1 = 3 at bits 42-55: '
    'low word 0x18xxxxxx (low 27 bits = format/layout), high word 0x00000c00; no FBC (+0xc bit 13 clear, image VA at +8/+0xc); one sampler state block (heap 0xf04...)',
    expect=sample_word(u, v, 4, 4))
run('t00L_base', 'C-tex', G4, coord_frag(u, v), 'same as t00 in fulllog mode: which bridge calls allocate/map the descriptor, sampler and texture memory',
    'NOREAD lines absent for the texture (mapped by texmap=1); descriptor/sampler states in a vendor heap that is CPU-mapped (6.16) so the .map has them',
    expect=sample_word(u, v, 4, 4), mode='log')
u, v = tc(5, 1, 8, 4)
run('t01_w8', 'C-tex', 'tex=1 texw=8 texh=4 pattern=grad', coord_frag(u, v), 'width 8 vs height 4: which size field is width',
    'texture state: W-1 = 7 at bits 27-40, H-1 = 3 at bits 42-55 (the target-state order, 6.2)', expect=sample_word(u, v, 8, 4))
u, v = tc(1, 5, 4, 8)
run('t02_h8', 'C-tex', 'tex=1 texw=4 texh=8 pattern=grad', coord_frag(u, v), 'mirror of t01',
    'W-1 = 3 at bits 27-40, H-1 = 7 at bits 42-55', expect=sample_word(u, v, 4, 8))
u, v = tc(3, 2, 5, 3)
run('t03_npot', 'C-tex', 'tex=1 texw=5 texh=3 pattern=grad', coord_frag(u, v), 'non-power-of-two texture: exact or padded sizes, allocation',
    'state sizes exact (4, 2); image allocation padded to 8x4 (powers of two) like the twiddled target (6.2)',
    expect=sample_word(u, v, 5, 3), held=True)
u, v = tc(1, 2, 4, 4)
run('t04_bgra', 'C-tex', G4 + ' texfmt=bgra8', coord_frag(u, v), 'BGRA8 texture: format field of the image state (or a swizzle field)',
    'the same bits change as for the bgra8 target state (state +0 bits 7/13, 6.1 #12); the read value is the same RGBA texel',
    expect=sample_word(u, v, 4, 4))
run('t05_r8', 'C-tex', G4 + ' texfmt=r8', coord_frag(u, v), 'R8 texture: format code and how G,B,A = 0,0,1 are produced',
    'another format code in state +0; G/B/A come from the texture unit (state swizzle) not from shader immediates; '
    'USC program identical to t00', expect=sample_word(u, v, 4, 4, fmt='r8'))
run('t06_lin', 'C-tex', G4 + ' textiling=linear', coord_frag(u, v), 'linear texture: layout field and stride field',
    'state +0 bits 0-2 = 4 (linear), +0xc carries (rowPitch/4 - 1) << 14 = 3 << 14 if rowPitch = 16 (else from TEXLAYOUT)',
    expect=sample_word(u, v, 4, 4))
run('t07_linhost', 'C-tex', G4 + ' textiling=linear texhost=1', coord_frag(u, v), 'linear texture written by the CPU (PREINITIALIZED, host memory): same state as t06?',
    'state words equal to t06 except the image VA; the upload submit has no transfer (barrier only)', expect=sample_word(u, v, 4, 4), held=True)
u, v = 2 / 4, tc(0, 2, 4, 4)[1]
run('t08_flin', 'C-tex', G4 + ' filter=linear tol=1', coord_frag(u, v), 'linear filter: which sampler bits are the mag/min filter',
    'one sampler word changes by 1-2 bits (mag and min); image state identical to t00; value = mean of texels (1,2),(2,2)',
    expect=linear_x(u, v, 4, 4))
uv = (1 + 1.5 / 4, tc(0, 2, 4, 4)[1])
for i, (am, nm, held) in enumerate([(0, 'repeat', False), (1, 'mirror', False), (2, 'clamp', False), (3, 'border', True)]):
    run('t%02d_%s' % (9 + i, nm), 'C-tex', G4 + ' addr=%d' % am, coord_frag(*uv), 'address mode %s (u = 1.375): the sampler address field' % nm,
        {0: 'reference for t10-t12: sampler words with address field = repeat (U and V both)',
         1: 'only the U and V address fields change (two equal 2-3 bit fields); texel x = 2',
         2: 'address fields = clamp; texel x = 3',
         3: 'address fields = border, plus a border colour (opaque white) somewhere: a sampler bit or a colour table entry'}[am],
        expect=sample_word(uv[0], uv[1], 4, 4, addr=am), held=held)
u, v = tc(37, 5, 64, 64)
run('t13_64', 'C-tex', 'tex=1 texw=64 texh=64 pattern=grad', coord_frag(u, v), '64x64 texture: FBC for sampled images? twiddle at size',
    'no FBC (TRANSFER_DST|SAMPLED, vendor gave FBC only to colour attachments); size fields 63/63; image 0x4000 bytes',
    expect=sample_word(u, v, 64, 64))
run('t14_64nomap', 'C-tex', 'tex=1 texw=64 texh=64 pattern=grad texmap=0', coord_frag(u, v), 'control: does mapping the texture memory (texmap) change the GPU words',
    'every GPU word equal to t13 (addresses may move); the texture memory is missing from the dump (NOREAD or absent)',
    expect=sample_word(u, v, 64, 64), held=True)
QF = tex_frag('o = texture(s, gl_FragCoord.xy / vec2(32.0));')
run('t15_quad', 'C-tex', 'tex=1 texw=8 texh=8 pattern=grad check=tex pos=2', QF, 'textured full-target triangle, uv from gl_FragCoord (M6 core picture)',
    'every pixel = texel(x/4, y/4); fragment program: fragcoord iterator + fmul by 1/32 + sample', expect=None)
run('t16_quad1', 'C-tex', 'tex=1 texw=32 texh=32 pattern=grad check=tex pos=2', QF, '1:1 texel per pixel (texture size = target)',
    'same code as t15, only the state size fields 31/31 change', expect=None, held=True)
run('t17_quadv', 'C-tex', 'tex=1 texw=8 texh=8 pattern=grad check=tex pos=2', tex_frag('o = texture(s, v0.xy);').replace(
    'layout(location = 0) out', 'layout(location = 0) in vec4 v0;\nlayout(location = 0) out'),
    'uv from a varying (how a Metal textured quad does it): iterated coordinate straight into the sample',
    'vertex program writes 2 more outputs; fragment sample reads the iterator; picture equal to t15',
    vert=('tri.vert', vary_vert('vec4(gl_Position.xy * 0.5 + 0.5, 0.0, 0.0)')), expect=None)
run('t18_unused', 'C-tex', 'tex=1 texw=4 texh=4 pattern=grad colour=0x%08x' % K, FRAG_PC, 'descriptor set bound but not read by the shader',
    'GPU words equal to the f00 baseline (no texture DOUTD): the vendor loads only what the shader uses', expect=K)

# --- D. blending (tri.frag, push colour) ---
for name, a, col, mode, q, p, held in [
    ('bl00_over', 'blend=1 tol=1', 0x80ff8040, 1, 'src-alpha over: where the blend state lives (PDS/USC end-of-fragment code or a fixed-function word)',
     'PowerVR blends in the fragment program: extra USC groups reading the tile colour (ld of the output register) + fmad; or the 3D state word with blend bits [guess: USC]', False),
    ('bl01_add', 'blend=2 tol=1', 0x40204010, 2, 'additive: the factor encoding (ONE, ONE)',
     'same structure as bl00 with an fadd instead of the fmad; alpha saturates to 0xff', False),
    ('bl02_a1', 'blend=1 tol=1', 0xff3366cc, 1, 'blend on with alpha 1.0 at run time: blend code kept (state is static)',
     'code equal to bl00 (blend is pipeline state, the value is not known at compile time)', False),
    ('bl03_a0', 'blend=1 tol=1', 0x00ffffff, 1, 'alpha 0: picture = clear colour',
     'code equal to bl00; every covered pixel = clear 0xff400000', True),
]:
    run(name, 'D-blend', a + ' colour=0x%08x' % col, FRAG_PC, q, p, expect=blend(col, CLEAR, mode), held=held)
run('bl04_two', 'D-blend', 'draws=2 pos=2 colour=0xff20c040 pos2=0 colour2=0x80ff0000 blend=1 tol=1', FRAG_PC,
    'opaque full draw then a blended draw on top in one pass (wallpaper + icon, M7): two pipelines in one render',
    'two fragment programs (opaque, blended) and two PDS state sets in one VDM stream; inner pixels = over(colour2, colour1)',
    expect=blend(0x80ff0000, 0xff20c040, 1))
run('bl05_bgra', 'D-blend', 'blend=1 tol=1 format=bgra8 colour=0x80ff8040', FRAG_PC,
    'blending into a BGRA8 target: only the target format bits change, or the blend code swizzles',
    'blend code equal to bl00; the target state format bits as in 6.1 #12', expect=blend(0x80ff8040, CLEAR, 1), held=True)

# --- E. scissor (full-target triangle, flat colour) ---
for name, a, q, p, held in [
    ('sc00_static', 'pos=2 scx=8 scy=8 scw=16 sch=16', 'static scissor: which words carry x, y, w, h',
     'a scissor rectangle word pair in the 3D/TA state (ISP scissor table entry: x0|x1, y0|y1 as 16-bit pixels, max inclusive 23)', False),
    ('sc01_dyn', 'pos=2 scx=8 scy=8 scw=16 sch=16 dynsc=1', 'dynamic scissor (vkCmdSetScissor, Metal setScissorRect): same words?',
     'GPU words equal to sc00 (the vendor writes the same table entry at record time)', False),
    ('sc02_top', 'pos=2 scx=0 scy=0 scw=32 sch=16', 'scissor = top half: x vs y order of the fields',
     'only the y-max field differs from the full-target words (15); no scissor-table change if the vendor folds it into the region clip', False),
    ('sc03_odd', 'pos=2 scx=5 scy=3 scw=7 sch=11', 'odd rectangle: predicted from sc00/sc02 rule',
     'x0 5, x1 11, y0 3, y1 13 in the fields found in sc00/sc02', True),
]:
    run(name, 'E-scissor', a + ' colour=0x%08x' % K, FRAG_PC, q, p, expect=K, held=held)

# --- F. several draws, index buffers ---
for name, a, q, p, held in [
    ('md00_two', 'draws=2 pos=1 pos2=3 colour2=0xff00ff00', 'two draws, same pipeline, other push constants: what repeats per draw',
     'second VDM draw block; a second fragment PDS data block (new push colour) but the same USC programs', False),
    ('md01_twovb', 'vb=1 draws=2 pos=1 pos2=3 colour2=0xff00ff00', 'two vb draws: firstVertex 3 in the VDM index/base words',
     'second draw block with vertex base 3 (index offset word) and the same vertex PDS', False),
    ('md02_i16', 'index=16', 'indexed draw, 16-bit indices: VDM index buffer address and size field',
     'VDM draw words gain the index buffer VA and an index-size field (16); vertex program unchanged', False),
    ('md03_i32', 'index=32', '32-bit indices: the index-size field', 'only the index-size bits and the address change against md02', False),
    ('md04_i16vb', 'index=16 vb=1', 'indexed + vertex buffer', 'md02 words + the r09 vb fetch, nothing new', False),
    ('md05_i16two', 'index=16 vb=1 draws=2 pos=1 pos2=3 colour2=0xff00ff00', 'two indexed draws, firstIndex 3',
     'predicted from md01 + md04: second block, index address + 6 bytes (or firstIndex field 3)', True),
    ('md06_over', 'draws=2 pos=0 pos2=0 colour2=0xff00ff00', 'same geometry twice, second colour wins (no depth): order kept, no culling of hidden draw',
     'two draw blocks, every covered pixel = colour2', False),
]:
    exp = 0xff00ff00 if 'draws=2' in a else K
    run(name, 'F-draws', a + ' colour=0x%08x' % K, FRAG_PC, q, p, expect=exp, held=held,
        vert=('tri_vb.vert', open(os.path.join(HERE, 'tri_vb.vert')).read()) if 'vb=1' in a else None)

# --- G. control ---
run('c00_base', 'G-ctrl', 'colour=0x%08x' % K, FRAG_PC, 'baseline repeat (va, no batch-4 option: old calls) for addresses of this batch',
    'identical to the f00 capture except allocation-dependent addresses', expect=K)


def check_tex_model():
    """Independent re-derivation of captri's check=tex mapping for the 32x32 target (nearest, uv = fragcoord/32)."""
    for tw in (8, 32):
        for x in range(32):
            a = nearest((x + 0.5) / 32, 0.5, tw, tw)[0]
            assert a == int((x + 0.5) * tw / 32), (tw, x)


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    check_tex_model()
    assert len(R) <= 60 and len({r['name'] for r in R}) == len(R)
    lines = []
    for r in R:
        e = r['expect']
        args = r['args'] + ('' if e is None or 'expect=' in r['args'] or r['group'] == 'G-ctrl' else ' expect=0x%08x' % e)
        r['full'] = args
        lines.append('%-12s %-9s %-4s %s %s\n    args: %s\n    Q: %s\n    predict: %s' % (
            r['name'], r['group'], r['mode'], 'HELD' if r['held'] else '    ',
            'expect=%08x' % e if e is not None else ('expect=per-pixel' if 'check=tex' in args else 'expect=all clear'),
            args, r['q'], r['p']))
    groups = {}
    for r in R: groups[r['group']] = groups.get(r['group'], 0) + 1
    summ = '%d runs: %s; held out %d' % (len(R), ', '.join('%s %d' % kv for kv in groups.items()), sum(r['held'] for r in R))
    if a[0] == '--list': print('\n'.join(lines)); print(summ); return 0
    out = os.path.abspath(a[0]); spv = '--spv' in a
    glslc = None
    if spv:
        import paths
        glslc = paths.glslc()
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
                    p = subprocess.run([glslc, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')],
                                       capture_output=True, text=True)
                    if p.returncode: bad += 1; print('COMPILE FAIL', r['name'], fn, p.stderr.strip())
            j.write('%s %s %s dir=tex/%s\n' % (r['name'], r['mode'], r['full'], r['name']))
    open(os.path.join(out, 'plan.txt'), 'w').write('\n'.join(lines) + '\n' + summ + '\n')
    print(summ); print('%d compile failures' % bad if spv else 'no SPIR-V (--spv not given)')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
