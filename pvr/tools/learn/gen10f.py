"""Round 10: twins. Each shader is our own GLSL that rounds to half exactly where the vendor's live program of an iOS pipeline does (read off the UI cache,
2026-12-23), and nowhere else; the data layout is ours (two or three DMAs, constants as f32). Compile only.

  t10_cs*      half(half(colour) * texel), then times the factor: the pipeline that failed in both4. Also without the factor, and with an f32 colour
  t10_dither*  half(noise - 0.5), all else f32, one rounding at the output; the limit is infinite where a colour lies above its alpha
"""
import concurrent.futures, inspect                                 # first: this folder's dis.py would stand in for Python's
import gen, gen9f
import collections, hashlib, json, os, sys
from gen9f import H, U2, S0, V, TILE

Q = 'layout(std140, set = 0, binding = 3) uniform U {\n' + ''.join('  layout(offset = %d) vec4 %s;\n' % (16 * i, x) for i, x in enumerate('abcdeqr')) + '} u;\n'


def frag10():
    vert, _ = gen.fvert(); out = []
    def new(name, pre, result, decl, args):
        f = H + decl + V + 'layout(location = 0) out vec4 o;\nvoid main() {\n' + ''.join('  %s;\n' % x for x in pre) + '  o = %s;\n}\n' % result
        out.append(dict(name=name, kind='f', fam='f10_' + name.split('_')[1], frag=f, vert3=vert, args='format=bgra8 ' + args, vars={}, attrs={}, held=False, pred=None, twin=None, old=None, why='round 10: twins', target=10))
    HC, FC = ['f16vec4 c = f16vec4(col)'], ['vec4 c = col']; T1 = gen.TEXD + U2 + Q
    for bl in ('', '_bl'):
        A = gen.TARG + ' ' + gen.UARG + (' blend=3' if bl else '') + TILE + ' dyn=1 c0only=1'
        for v, s in (('', S0), ('_cl', 'texture(t, clamp(uv, u.a.xy, u.a.zw), u2.bias)')):
            new('t10_cs%s%s' % (v, bl), HC + ['vec4 s = ' + s, 'f16vec4 p = f16vec4(vec4(c) * s)'], 'vec4(vec3(p.rgb) * u.q.x, p.a)', T1, A)
        new('t10_csn' + bl, HC + ['vec4 s = ' + S0], 'vec4(c) * s', T1, A)
        new('t10_csf' + bl, FC + ['vec4 s = ' + S0, 'f16vec4 p = f16vec4(c * s)'], 'vec4(vec3(p.rgb) * u.q.x, p.a)', T1, A)
        new('t10_csa' + bl, HC + ['float s = %s.a' % S0, 'f16vec4 p = f16vec4(vec4(c) * s)'], 'vec4(vec3(p.rgb) * u.q.x, p.a)', T1, A)
        N = ['f16vec4 z = f16vec4(texture(t1, vec2(uvec2(gl_FragCoord.xy)) / 32.0, 0.0) - 0.5)', 'vec4 zq = vec4(z) * u.q.x', 'vec3 y = zq.rgb * s.a + s.rgb',
             'float a = clamp(s.a + (s.a > 0.0 && s.a < 1.0 ? zq.a : 0.0), 0.0, 1.0)', 'float lim = (any(greaterThan(abs(s.rgb), vec3(s.a))) ? uintBitsToFloat(0x7f800000u) : a) * u.q.y', 'y = min(y, vec3(lim))']
        D = gen.TARG + ' tex2=1 ' + gen.UARG + (' blend=3' if bl else '') + TILE + ' dyn=1 c0only=1'
        for v, s in (('', S0), ('_cl', 'texture(t, clamp(uv, u.a.xy, u.a.zw), u2.bias)')):
            for k, e in (('', 'vec4(y * u.q.z, a)'), ('n', 'vec4(y, a)')): new('t10_dither%s%s%s' % (k, v, bl), ['vec4 s = ' + s] + N, e, gen.TEX2D + U2 + Q, D)
    assert len({x['name'] for x in out}) == len(out)
    return out


def frag11(steps=('',)):
    """Round 11: what iOS's shader says, every rounding of it, in our data layout. (frag10 said what the vendor made of it, and the vendor made something else of that.)
    _u: the draw's constants rounded once more, as a half of iOS's is one; _f: as they are"""
    vert, _ = gen.fvert(); out = []; B = [' blend=3', '']
    def new(name, pre, result, decl, args):
        f = H + decl + V + 'layout(location = 0) out vec4 o;\nvoid main() {\n' + ''.join('  %s;\n' % x for x in pre) + '  o = %s;\n}\n' % result
        out.append(dict(name=name, kind='f', fam='f11', frag=f, vert3=vert, args='format=bgra8 ' + args, vars={}, attrs={}, held=False, pred=None, twin=None, old=None, why='round 11', target=11))
    CL = 'texture(t, clamp(uv, u.a.xy, u.a.zw), u2.bias)'
    # an f32 step between the sampler and the rounding that keeps the value: iOS's shader has one, the decoding of XR formats, also where the format is another
    STEP = {'': '%s', 'one': '%s * u.r.x', 'zero': '%s + u.r.y', 'xr': 'xr(%s)'}; XR = 'vec4 xr(vec4 x) { return u.r.z != 0.0 ? (clamp(x * 1023.0 - 384.0, -384.0, 639.0)) * 0.001960784 : x; }\n'
    for st, k in ((x, y) for x in steps for y in ('uf' if x == '' else 'f')):
        W4, W3, W1 = (lambda x: 'vec4(f16vec4(%s))' % x), (lambda x: 'vec3(f16vec3(%s))' % x), (lambda x: 'float(float16_t(%s))' % x); c = W1 if k == 'u' else (lambda x: x)
        for bl, b in (('_bl', B[0]), ('', B[1])):
            A = gen.TARG + ' ' + gen.UARG + b + TILE + ' dyn=1 c0only=1'; D = gen.TARG + ' tex2=1 ' + gen.UARG + b + TILE + ' dyn=1 c0only=1'
            for v, s in (('', S0), ('_cl', CL)):
                nm = '%s%s_%s%s' % (v, '_' + st if st else '', k, bl); X = Q + (XR if st == 'xr' else ''); s = STEP[st] % s; n_ = STEP[st] % 'texture(t1, vec2(uvec2(gl_FragCoord.xy)) / 32.0, 0.0)'
                new('t11_cs' + nm, ['vec4 s = ' + W4(s), 'vec4 c = ' + W4('col'), 'vec4 p = ' + W4('c * s'), 'float h = ' + c('u.q.x'), 'vec3 r = ' + W3('h * p.rgb')], 'vec4(r, p.a)', gen.TEXD + U2 + X, A)
                new('t11_dither' + nm, ['vec4 s = ' + W4(s), 'float q = ' + c('u.q.x'), 'float y = ' + c('u.q.y'), 'float h = ' + c('u.q.z'), 'vec4 n = ' + W4(n_), 'vec4 z = ' + W4('n - 0.5'),
                    'vec4 zq = ' + W4('z * q'), 'vec3 za = ' + W3('zq.rgb * s.a'), 'vec3 e = ' + W3('za + s.rgb'), 'float a = ' + W1('(s.a > 0.0 && s.a < 1.0 ? zq.a : 0.0) + s.a'), 'a = clamp(a, 0.0, 1.0)',
                    'float lim = any(greaterThan(abs(s.rgb), vec3(s.a))) ? uintBitsToFloat(0x7f800000u) : a', 'lim = ' + W1('lim * y'), 'e = min(e, vec3(lim))', 'vec3 r = ' + W3('h * e')], 'vec4(r, a)', gen.TEX2D + U2 + X, D)
    assert len({x['name'] for x in out}) == len(out)
    return out


CONTROLS = ('f_t3_n4', 'f_t3_n4_bl')                                   # of learn8, compiled once more: the same words, or nothing here counts
# twin -> sha256 (its first 16 digits) of the live program that makes the same products and roundings; the live programs lie in the UI cache, never in git
LIVE = {'t10_cs_bl': '2eb2a8c8529080c5', 't10_csn_bl': '38e2b02d7984e1e0'}
README = '''
twins1 (written by pvr/tools/learn/gen10f.py --package, NOT run). Not one of learn.py's rounds: `learn.py take` does not know it; its state is not touched.
Our own shaders that round to half where the vendor's live programs of two iOS pipelines do, and two controls of learn8. What it is for:
  colour x texel x factor (741 binds of run1 directly) and the dither (10,738): both refused today, because our program rounds elsewhere.
THE BAR, frozen in pred.txt before the run:
  1. Controls: both programs word for word those of learn8. If one is not, nothing here counts.
  2. t10_cs_bl and t10_csn_bl: the trees of products and roundings of the live programs (judge.py), the same leaves halves. Then that captured program,
     whole and unchanged, may become ours for this shape; it still needs an equal picture of a drawn capture.
  3. t10_dither*: exactly four roundings before the outputs' own, each of a sum with a constant (noise - 0.5). Judge.py cannot read sums yet:
     that needs its own blind test before a dither is ours.
Afterwards, offline:  python3 pvr/tools/learn/gen10f.py --score %s SEEN      (SEEN: the export judge.py reads, vendor code, never in git)
(The line about learn.py take above does not apply.)
'''


def pred(L):
    o = ['CONTROL %s: word for word as in learn8' % c for c in CONTROLS]
    for s in L:
        n = s['name']
        if n in CONTROLS: continue
        if n in LIVE: o.append('%s: the trees of the live program %s' % (n, LIVE[n]))
        elif 'dither' in n: o.append('%s: four roundings before the outputs\' own, each a sum with a constant' % n)
        elif n.startswith('t10_csf'): o.append('%s: a colour in f32, its product with the texel rounded, then the factor' % n)
        else: o.append('%s: open' % n)
    return o


def make(d):
    import learn
    d = os.path.abspath(d); up = d
    if os.path.exists(d): raise SystemExit(d + ' exists')
    while up != '/':
        up = os.path.dirname(up)
        if os.path.exists(up + '/.git'): raise SystemExit('refused: %s lies in a repository' % d)
    old = {s['name']: s for s in json.load(open(learn.P + '/learn8/spec.json'))}; L = [dict(old[c], held=False) for c in CONTROLS] + frag10()
    os.makedirs(d + '/push/lists'); bad = gen.compile_all(L, d + '/push', gen.fvert()[0], jobs=2); os.rename(d + '/push/src', d + '/src')
    if bad: raise SystemExit('COMPILE FAILURES %s' % bad[:4])
    learn.package(d, os.path.basename(d), [], L); json.dump(L, open(d + '/spec.json', 'w'), indent=0)
    open(d + '/pred.txt', 'w').write('\n'.join(pred(L)) + '\n'); h = hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest(); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % h)
    open(d + '/README.txt', 'a').write(README % ('$PVRSP/' + os.path.relpath(d, learn.P))); print(len(L), 'shaders,', d, h[:16])


# --- the same shaders drawn (pvr/capfac.c, set0=1): every 8-bit texel, eight colours of exact halves, against a model of the arithmetic
VERT = """#version 450
layout(location = 0) in vec4 p;
layout(location = 1) in vec2 t;
layout(location = 2) in vec4 c;
layout(location = 0) noperspective out vec2 uv;
layout(location = 1) noperspective out vec4 col;
void main() { gl_Position = p; uv = t; col = c; }
"""
DST = (0x40, 0x20, 0x30, 0x80)                                       # R G B A of what is there before a draw `over`


def modelled(shape, h, q=None, qy=1.0, over=False, how='twin'):
    """rows 0 to 15 as words. how: 'twin', the roundings of the shader; 'once', none but the output's own. The dither's model was held against capfac3's
    pictures of iOS's own module first: 0 of 4,096 pixels off without inner roundings"""
    import math
    from genfac import half, f32, bits, texel, COL, u8, rnd
    H, out = (half if how == 'twin' else f32), []
    for y in range(16):
        c = [bits(v) for v in COL[y % 8]]
        for x in range(256):
            s = [f32(v / 255) for v in texel(x, y)]
            if shape == 'dither':
                w = rnd(x % 32 | y % 32 * 32 | 0x20000); z = [H(f32(f32((w >> k & 255) / 255) - .5)) for k in (16, 8, 0, 24)]; zq = [f32(v * q) for v in z]
                a = min(max(f32(s[3] + (zq[3] if 0 < s[3] < 1 else 0.0)), 0.0), 1.0); lim = (math.inf if any(abs(v) > s[3] for v in s[:3]) else a) * qy
                o = [f32(h * min(f32(zq[i] * s[3] + s[i]), lim)) for i in range(3)] + [a]
            else:
                t = [s[3]] * 4 if shape == 'csa' else s; p = [H(f32(a * b)) for a, b in zip(c, t)]
                o = p if shape == 'csn' else [f32(h * v) for v in p[:3]] + [p[3]]
            o = [half(v) for v in o]
            if over: o = [half(v + half(half(f32(d / 255)) * half(1 - min(max(o[3], 0.0), 1.0)))) for v, d in zip([min(max(v, 0.0), 1.0) for v in o], DST)]      # the blend rule of capfac2's pictures
            o = [u8(v) for v in o]; out.append(o[2] | o[1] << 8 | o[0] << 16 | o[3] << 24)
    return out


Q16 = '#extension GL_EXT_spirv_intrinsics : require\nspirv_instruction(id = 116) vec4 q16(vec4 x);\n'                                             # OpQuantizeToF16


def quantized(f):
    """a twin's text with OpQuantizeToF16 for each f16vec4(...): the same roundings, in 32 bits"""
    import re
    o, n = re.subn(r'f16vec4 (\w+) = f16vec4\((.*)\);', r'vec4 \1 = q16(\2);', f); i = o.index('layout(')
    if not n or 'f16' in o[i:]: raise SystemExit('quantized: a half is left')
    return o[:i] + Q16 + o[i:]


def form(b, how):
    """a module with its roundings to half in another form. nc: values run straight through (spirv-opt -O) and the conversions to and from 16 bits are decorated
    NoContraction, as in the live modules; raw: decorated, but as glslc writes it, through variables; all: nc and the arithmetic decorated too"""
    import struct, subprocess, tempfile
    from alu_gen import tool
    if how in ('plain', 'quant'): return b
    if how != 'raw':
        with tempfile.TemporaryDirectory() as t:
            open(t + '/a', 'wb').write(b); subprocess.run([tool('spirv-opt'), '-O', t + '/a', '-o', t + '/b'], check=True); b = open(t + '/b', 'rb').read()
    w = struct.unpack('<%dI' % (len(b) // 4), b); I = []; i = 5
    while i < len(w): n = w[i] >> 16; I.append(list(w[i:i + n])); i += n
    op = lambda x: x[0] & 0xffff; ids = [x[2] for x in I if op(x) == 115 or how == 'all' and op(x) in (129, 131, 133, 136, 142)]; k = max(j for j, x in enumerate(I) if op(x) in (71, 72)) + 1
    I[k:k] = [[3 << 16 | 71, y, 42] for y in ids]; o = list(w[:5]) + [y for x in I for y in x]; return struct.pack('<%dI' % len(o), *o)


def drawn(d, forms=None):
    """twins1's shaders in 256 x 32 pictures"""
    import struct, shutil, learn
    sys.path.insert(0, os.path.join(learn.HERE, '..', '..', 'sh')); import gencapmix as M; from genfac import bits, FACTORS
    d = os.path.abspath(d); up = d
    if os.path.exists(d): raise SystemExit(d + ' exists')
    while up != '/':
        up = os.path.dirname(up)
        if os.path.exists(up + '/.git'): raise SystemExit('refused: %s lies in a repository' % d)
    if forms: return drawn2(d, M, bits, dict(FACTORS), forms)
    f = lambda v: struct.pack('<f', v).hex(); L = {s['name']: s for s in frag10()}; J = []; F = dict(FACTORS)
    for sh in ('cs', 'csn', 'csf', 'csa'):
        for hn in (('1',) if sh == 'csn' else F if sh in ('cs', 'csa') else ('0921', '075')):
            J.append((sh, 't10_%s_bl' % sh, hn, None, None, False))
        J += [(sh, 't10_%s_bl' % sh, '1' if sh == 'csn' else '0921', None, None, True), (sh, 't10_%s' % sh, '1' if sh == 'csn' else '0921', None, None, False)]
    J.append(('cs', 't10_cs_cl_bl', '0921', None, None, False))
    for qn, qy, hn in (('1', 1.0, '0921'), ('1', 1.0, '1'), ('1', 0.5, '0921'), ('0921', 1.0, '0921'), ('15', 1.0, '075')): J.append(('dither', 't10_dither_bl', hn, qn, qy, False))
    J += [('dither', 't10_dither_bl', '0921', '1', 1.0, True), ('dither', 't10_dither', '0921', '1', 1.0, False), ('dither', 't10_dither_cl_bl', '0921', '1', 1.0, False), ('dither', 't10_dithern_bl', '1', '1', 1.0, False), ('dither', 't10_dithern', '1', '1', 1.0, False)]
    os.makedirs(d + '/push/lists'); bad = gen.compile_all([dict(L[n], vert=None, vert3=VERT) for n in sorted({j[1] for j in J})], d + '/push', VERT, jobs=2); shutil.rmtree(d + '/push/src'); os.rmdir(d + '/push/lists'); shutil.rmtree(d + '/push/spv')
    if bad: raise SystemExit('COMPILE FAILURES %s' % bad[:3])
    if M.tool('capfac.c', d + '/push/captri'): raise SystemExit('BUILD')
    lines, preds, pj = [], [], {}
    for sh, n, hn, qn, qy, over in J:
        h = bits(F[hn]); q = bits(F[qn]) if qn else None; name = n[4:] + '_h' + hn + ('_q%s_%s' % (qn, str(qy).replace('.', '')) if qn else '') + ('_over' if over else ''); dn = 'dithern' in n
        a, b = (modelled(sh, 1.0 if dn else h, q, qy or 1.0, over, w) for w in ('twin', 'once')); k = sum(x != y for x, y in zip(a, b)); assert name not in pj; pj[name] = dict(shader=n, twin=a, once=b)
        mem = ['1:0:' + f(0.0) + f(0.0) + f(1.0) + f(1.0), '1:80:' + (f(q) + f(qy) + f(1.0 if dn else h) if qn else f(h))]
        lines.append('%s va name=%s set0=1 va=0:0:4f,1:16:2f,2:32:4h att=3 blend=%d clr=%s mem=%s dir=tex/%s' % (name, name, '_bl' in n, '%02x%02x%02x%02x' % DST if over else '00000000', ','.join(mem), n))
        preds.append('%s: rows 0 to 15 are the twin\'s model, 4,096 pixels, none off; %d of them differ from the model that rounds once' % (name, k))
    M.finish(d, lines, preds, 'twins1d graphics'); json.dump(pj, open(d + '/pred.json', 'w'))
    with open(d + '/pred.sha256', 'w') as o:
        for x in ('pred.txt', 'pred.json'): o.write('%s  %s\n' % (hashlib.sha256(open(d + '/' + x, 'rb').read()).hexdigest(), x))
    open(d + '/README.txt', 'w').write(README_D % dict(n=len(lines), d='$PVRSP/' + os.path.relpath(d, learn.P))); print(len(lines), 'jobs', d)


def dumped(p):
    """the per-pixel program of a drawn dump (capfac), found by its entry: learn.program looks where the learn captures have it"""
    import frag_fields as FF
    B = FF.load_dump(p); e = FF.words(B, 0xed00000d10, 4); a = 0xe000000000 + (FF.words(B, 0xda00000000 + ((e[0] & 0x7fffffff) << 4), 2)[0] << 2); w = []
    while 0x8000031c not in w:
        q = FF.words(B, a + 4 * len(w), 16) or FF.words(B, a + 4 * len(w), 1)
        if not q or len(w) > 4096: raise ValueError('no program at %x' % a)
        w += q
    return w[:w.index(0x8000031c) + 1]


def drawn2(d, M, bits, F, which):
    """twins2: the shaders of twins1 in four forms of their roundings, each drawn with the vendor's program kept; twins3: those of frag11 in two"""
    import struct, learn
    from alu_gen import tool
    f = lambda v: struct.pack('<f', v).hex(); L = {s['name']: s for s in (frag10() if which == 2 else frag11() if which == 3 else frag11(('one', 'zero', 'xr')))}; val = tool('spirv-val'); lines, preds, pj = [], [], {}
    J = [('nc', 'cs', 't10_cs_bl', '0921', None), ('nc', 'cs', 't10_cs_bl', '15', None), ('nc', 'cs', 't10_cs', '0921', None), ('nc', 'cs', 't10_cs_cl_bl', '0921', None), ('nc', 'csn', 't10_csn_bl', '1', None), ('nc', 'csa', 't10_csa_bl', '0921', None),
         ('nc', 'dither', 't10_dither_bl', '0921', '1'), ('nc', 'dither', 't10_dither_bl', '1', '1'), ('nc', 'dither', 't10_dither_bl', '075', '15'), ('nc', 'dither', 't10_dither', '0921', '1'), ('nc', 'dither', 't10_dither_cl_bl', '0921', '1'), ('nc', 'dither', 't10_dithern_bl', '1', '1')]
    two = [('cs', 't10_cs_bl', '0921', None), ('dither', 't10_dither_bl', '0921', '1')]; J += [(k, *x) for k in ('raw', 'all', 'plain') for x in two]
    J += [('quant', *x) for x in two + [('cs', 't10_cs_bl', '15', None), ('cs', 't10_cs', '0921', None), ('dither', 't10_dither_bl', '1', '1'), ('dither', 't10_dither_cl_bl', '0921', '1'), ('dither', 't10_dither', '0921', '1')]]
    if which == 3:
        J = [(k, 'cs', 't11_cs%s' % n, h, None) for k, n, h in (('nc', '_u_bl', '0921'), ('nc', '_u_bl', '15'), ('nc', '_u', '0921'), ('nc', '_cl_u_bl', '0921'), ('nc', '_f_bl', '0921'), ('nc', '_f_bl', '15'), ('plain', '_u_bl', '0921'), ('plain', '_f_bl', '0921'))]
        J += [(k, 'dither', 't11_dither%s' % n, h, q) for k, n, h, q in (('nc', '_u_bl', '0921', '1'), ('nc', '_u_bl', '1', '1'), ('nc', '_u', '0921', '1'), ('nc', '_cl_u_bl', '0921', '1'), ('nc', '_f_bl', '0921', '1'), ('nc', '_f_bl', '1', '1'), ('plain', '_u_bl', '0921', '1'), ('plain', '_f_bl', '0921', '1'))]
    if which == 4:
        J = [('plain', 'cs', 't11_cs_%s_f%s' % (st, bl), h, None) for st in ('one', 'zero', 'xr') for bl, h in (('_bl', '0921'), ('_bl', '15'), ('', '0921'))] + [('plain', 'dither', 't11_dither_%s_f%s' % (st, bl), h, '1') for st in ('one', 'zero', 'xr') for bl, h in (('_bl', '0921'), ('_bl', '1'), ('', '0921'))]
        J += [('plain', sh, 't11_%s_cl_%s_f_bl' % (sh, st), '0921', q) for st in ('one', 'zero', 'xr') for sh, q in (('cs', None), ('dither', '1'))]
    os.makedirs(d + '/push'); src = d + '/glsl'; bad = gen.compile_all([dict(L[n], vert=None, vert3=VERT) for n in sorted({j[2] for j in J})] + [dict(L[n], name='quant_' + n, frag=quantized(L[n]['frag']), vert=None, vert3=VERT) for n in sorted({j[2] for j in J if j[0] == 'quant'})], src, VERT, jobs=2)
    if bad: raise SystemExit('COMPILE FAILURES %s' % bad[:3])
    for how, sh, n, hn, qn in J:
        t = '%s/push/tex/%s_%s' % (d, how, n)
        if not os.path.exists(t):
            os.makedirs(t); open(t + '/tri.vert.spv', 'wb').write(open('%s/tex/%s/tri.vert.spv' % (src, n), 'rb').read()); open(t + '/tri.frag.spv', 'wb').write(form(open('%s/tex/%s%s/tri.frag.spv' % (src, 'quant_' if how == 'quant' else '', n), 'rb').read(), how))
            import subprocess; q = subprocess.run([val, '--target-env', 'vulkan1.3', t + '/tri.frag.spv'], capture_output=True, text=True)
            if q.returncode: raise SystemExit('spirv-val %s: %s' % (t, q.stderr[:300]))
        h, q = bits(F[hn]), bits(F[qn]) if qn else None; dn = 'dithern' in n; name = '%s_%s_h%s%s' % (how, n[4:], hn, '_q' + qn if qn else ''); a, b = (modelled(sh, 1.0 if dn else h, q, 1.0, False, w) for w in ('twin', 'once')); k = sum(x != y for x, y in zip(a, b))
        pj[name] = dict(shader=how + '_' + n, shape=sh, form=how, twin=a, once=b); mem = ['1:0:' + f(0.0) + f(0.0) + f(1.0) + f(1.0), '1:80:' + (f(q) + f(1.0) + f(1.0 if dn else h) if qn else f(h))] + (['1:96:' + f(1.0) + f(0.0) + f(0.0)] if which == 4 else [])
        lines.append('%s va name=%s set0=1 live=1 va=0:0:4f,1:16:2f,2:32:4h att=3 blend=%d clr=00000000 mem=%s dir=tex/%s_%s' % (name, name, '_bl' in n, ','.join(mem), how, n))
        preds.append('%s: %s; the two models differ in %d pixels' % (name, "expected the live model (texel unrounded, one inner rounding)" if which > 2 else "expected the twin's model" if how == 'nc' else 'expected one rounding (twins1: folded)' if how == 'plain' else 'open: which of the two models', k))
    import shutil; shutil.rmtree(src)
    if M.tool('capfac.c', d + '/push/captri'): raise SystemExit('BUILD')
    M.finish(d, lines, preds, 'twins2 graphics'); json.dump(pj, open(d + '/pred.json', 'w'))
    with open(d + '/pred.sha256', 'w') as o:
        for x in ('pred.txt', 'pred.json'): o.write('%s  %s\n' % (hashlib.sha256(open(d + '/' + x, 'rb').read()).hexdigest(), x))
    open(d + '/README.txt', 'w').write({2: README_2, 3: README_3, 4: README_4}[which] % dict(n=len(lines), d='$PVRSP/' + os.path.relpath(d, learn.P))); print(len(lines), 'jobs', d)


README_4 = '''%(d)s (pvr/tools/learn/gen10f.py --twins4; NOT run). %(n)d jobs, one draw of 32 quads each, sent by the vendor's driver; no submit of ours. Our own shaders.
What it asks. twins3 said every step iOS's shader says, and the vendor rounded every step, the texel too (looked at afterwards: 0 of 4,096 pixels off that model in its 8 colour jobs): it lets
the sampler deliver halves. In iOS's shader the texel passes f32 arithmetic first, the decoding of XR formats, also when the format is another. Here is such a step that keeps the value:
  one   times a constant of the draw that is 1.0       zero  plus one that is 0.0       xr  the decoding itself, chosen by a constant of the draw, as in iOS's
THE BAR, frozen in pred.txt and pred.json, is that of twins3: a step is good for a shape only if every one of its 4 pictures is the live model in all 4,096 pixels (the texel unrounded, one
inner rounding: live1), and its program has the live one's roundings: colour x texel, the tree of 8ff2dc; the dither, four halves before the outputs, each a sum with a constant.
Expected: xr does. one and zero: open, they are cheaper. One pixel off, or a program I cannot read: not met.
A good one gives the vendor's program for our layout. Before iOS's pass uses it: for 8ff2dc the judge and the list; for the dither first the judge's sums and their blind test.
Run (iOS off, the phone's lock and PHONE-STOP as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd %(d)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py %(d)s --phone /data/local/tmp/smelttwins4
Afterwards:  python3 pvr/tools/learn/gen10f.py --score2 %(d)s $PVRSP/learn4work/seen.txt
'''


README_3 = '''%(d)s (pvr/tools/learn/gen10f.py --twins3; NOT run). %(n)d jobs, one draw of 32 quads each, sent by the vendor's driver; no submit of ours. Our own shaders.
What it asks. twins1 and twins2 wrote what the vendor's live programs compute, and the vendor folded the inner rounding away. The live modules say more: they round the texel too, and
every step. Two of them that differ in one shuffle (8ff2dc, 0148e7) come out with and without the inner rounding, so it is the compiler's own rewriting that puts it there. Here our
shaders say all that iOS's say, in our data layout.   _u: the draw's constants rounded once more   _f: as they are   nc: conversions decorated as in the live modules   plain: not
THE BAR, frozen in pred.txt and pred.json. A form (nc_u, nc_f, plain_u or plain_f) is good for a shape only if every one of its pictures is the LIVE model in all 4,096 pixels (the texel
unrounded, one inner rounding: what live1's pictures were), and its program has the roundings of the live one: colour x texel, the tree of 8ff2dc; the dither, four halves before the
outputs, each a sum with a constant. Expected: all four forms do. One pixel off, or a program I cannot read: not met.
A good form gives the vendor's program for our layout; it may then go into the compiler whole and unchanged. The dither still needs the judge's sums and their blind test.
Run (iOS off, the phone's lock and PHONE-STOP as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd %(d)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py %(d)s --phone /data/local/tmp/smelttwins3
Afterwards:  python3 pvr/tools/learn/gen10f.py --score2 %(d)s $PVRSP/learn4work/seen.txt
'''


README_2 = '''%(d)s (pvr/tools/learn/gen10f.py --twins2; NOT run). %(n)d jobs, one draw of 32 quads each, sent by the vendor's driver; no submit of ours. Our own shaders.
What it asks: in which form of our module does the vendor keep the inner rounding to half that iOS's live programs have (live1: 8ff2dc and the dither)? twins1 had the plain
form and all were folded away.   
  nc     values run straight through and the conversions are decorated NoContraction, as in the live modules    raw  decorated, but through variables    all  the arithmetic decorated too
  quant  OpQuantizeToF16, whose roundings the vendor kept in capfac2                                                plain  the control
THE BAR, frozen in pred.txt and pred.json. A form is good for a shape only if every one of its pictures is the twin's model in all 4,096 pixels where the two models differ
in at least 40, and its program has the inner roundings: colour x texel, the tree of the live program; the dither, four halves before the outputs, each a sum with a constant.
  nc: 12 jobs must do so. If one does not, nc is not the answer for that shape. raw, all, quant: open; quant must do so in all of its 7 jobs to count, for the case that nc fails. plain: must be one rounding, or the package says nothing.
A good form gives the vendor's program for our data layout. That program, whole and unchanged, may then go into the compiler; the pictures here are its drawn capture. Before iOS's
pass uses it, the judge still has to call it equal to the live program, and for the dither it must learn to read sums first, with a blind test of its own.
Run (iOS off, the phone's lock and PHONE-STOP as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd %(d)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py %(d)s --phone /data/local/tmp/smelttwins2
Afterwards:  python3 pvr/tools/learn/gen10f.py --score2 %(d)s $PVRSP/learn4work/seen.txt
'''


def score2(d, seen):
    import struct, learn, judge
    for l in open(d + '/pred.sha256'):
        h, x = l.split()
        if hashlib.sha256(open(d + '/' + x, 'rb').read()).hexdigest() != h: raise SystemExit(x + ' changed after it was frozen')
    sha = lambda w: hashlib.sha256(b''.join(x.to_bytes(4, 'little') for x in w)).hexdigest()[:16]; live = {sha(e['vendor']): e['vendor'] for e in judge.lines(seen)}; T = collections.defaultdict(list)
    def typed(v): return (v[0], *map(typed, v[1:])) if v[0] != 'leaf' else ('leaf', ('U ' if v[1][0] == 'S' else 'V ') + v[1] + '.' + v[2], 'any' if v[1][0] == 'S' else v[2])
    for n, j in json.load(open(d + '/pred.json')).items():
        try: p = struct.unpack('<8192I', open('%s/out/%s.bgra' % (d, n), 'rb').read()); w = dumped('%s/out/%s.va.ta3d' % (d, n))
        except Exception as e: print('%-30s missing (%r)' % (n, e)); T[j['form'], j['shape']].append(False); continue
        off = [sum(a != b for a, b in zip(p, j[m])) for m in ('twin', 'once')]; k = sum(a != b for a, b in zip(j['twin'], j['once']))
        if j['shape'] == 'dither': q = inner(w); prog, say = q == [('add', True)] * 4, 'inner halves %s' % q
        else:
            try:
                t = judge.judge(w)[0]; ref = {'cs': LIVE['t10_cs_bl'], 'csn': LIVE['t10_csn_bl']}.get(j['shape'])
                prog = judge.same(judge.judge(live[ref])[0], [typed(x) for x in t]) is not None if ref else None; say = ' ; '.join(judge.show(x) for x in t[:1] + t[3:])
            except judge.No as e: prog, say = False, 'not read: %s' % e
        key = next((x for x in ('one', 'zero', 'xr') if '_%s_f' % x in j['shader']), '') or j['form'] + next((x for x in ('_u', '_f') if 't11_' in j['shader'] and (x + '_' in j['shader'][8:] + '_')), '')
        T[key, j['shape']].append((not off[0] and prog is not False) if j['form'] != 'plain' or 't11_' in j['shader'] else not off[1])
        print('%-30s %3d words, off twin %4d, once %4d (they differ in %d); program %s: %s' % (n, len(w), *off, k, {True: 'as the live one', False: 'NOT as the live one', None: 'no live one'}[prog], say[:90]))
    for (f, sh), v in T.items(): print('%-6s %-7s %d of %d%s' % (f, sh, sum(v), len(v), '' if all(v) else '  NOT MET'))


README_D = '''%(d)s: twins1's shaders DRAWN (pvr/tools/learn/gen10f.py --drawn; NOT run). %(n)d jobs, one draw of 32 quads each, sent by the vendor's driver; no submit of ours.
Run it only if twins1 met its bar (both controls right, the two product twins right, the dithers right). Our own shaders and pictures; after the run out/ also
holds the vendor's programs of our shaders: outside of git.
Each picture shows all 256 values of a texel in 16 rows and eight colours that are exact halves. Rows 16 to 31 (a colour that changes along the row) are kept
and not judged: how the hardware iterates a colour is not in the model.
THE BAR, frozen in pred.txt and pred.json:
  1. every job RESULT PASS, and every picture the twin's model in all 4,096 pixels. One pixel off: that shape is not ours.
  2. the program drawn is the one twins1 captured, word for word but for the tile word of its write (bits 18 and 19). Otherwise the picture speaks of another one.
  A picture whose two models do not differ (pred.txt gives the number) proves nothing about the inner rounding and counts only as a control.
Run (iOS off, the phone's lock and PHONE-STOP as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd %(d)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py %(d)s --phone /data/local/tmp/smelttwins1d
Afterwards:  python3 pvr/tools/learn/gen10f.py --score-drawn %(d)s $PVRSP/twins1
'''


def score_drawn(d, twins, programs=True):
    import struct, learn, collections as C
    for l in open(d + '/pred.sha256'):
        h, x = l.split()
        if hashlib.sha256(open(d + '/' + x, 'rb').read()).hexdigest() != h: raise SystemExit(x + ' changed after it was frozen')
    T = C.Counter(); flat = lambda p: [x for g in p or [] for x in g]
    for n, j in json.load(open(d + '/pred.json')).items():
        try: p = struct.unpack('<8192I', open('%s/out/%s.bgra' % (d, n), 'rb').read())
        except Exception as e: T['no picture'] += 1; print('%-28s no picture (%s)' % (n, e)); continue
        off = [sum(a != b for a, b in zip(p, j[m])) for m in ('twin', 'once')]; r = '%4d off the twin\'s model, %4d off one rounding' % tuple(off); ok = not off[0]
        if programs:
            a, b = dumped('%s/out/%s.va.ta3d' % (d, n)), flat(learn.program('%s/out/%s.va.ta3d' % (twins, j['shader']))); w = [k for k, (x, y) in enumerate(zip(a, b)) if x != y]
            same = bool(a) and len(a) == len(b) and all(k == len(a) - 2 and (a[k] ^ b[k]) & ~(3 << 18) == 0 for k in w); ok = ok and same; r += ', the program ' + ('of twins1' if same else 'is ANOTHER (%d words, %d there, %d differ)' % (len(a), len(b), len(w)))
        T['right' if ok else 'WRONG'] += 1; print('%-28s %s' % (n, r))
    print(dict(T))


def inner(words):
    """the groups before the outputs' own that write halves: (operation, with a constant)"""
    import fdec, judge
    G = judge.groups(words); o = []; last = {}
    if (0x800101dc,) not in G: return [('not read: no end', False)]                      # as judge.judge says it: a refusal, never met
    end = G.index((0x800101dc,)); f = judge.first(G[end + 1][0])
    for k, g in enumerate(G[:end]):
        if not judge.isf(g): continue
        try: d = fdec.decode(g, (55, 56))
        except fdec.Open as e: o.append((k, 'not read: ' + str(e)[:30], False)); continue
        if 'D' in d and d['D'][1] != 'f32':
            if 'fwd' not in d and d['D'][0] in (f, f + 1): last[d['D']] = len(o)
            o.append((k, d['op'], any(x in d and d[x][0] == 'K' for x in 'ABC')))
    return [x[1:] for i, x in enumerate(o) if i not in last.values()]


def score(d, seen):
    import learn, judge
    if hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest() != open(d + '/pred.sha256').read().split()[0]: raise SystemExit('pred.txt changed after it was frozen')
    prog = lambda at, n: [x for g in learn.program('%s/out/%s.va.ta3d' % (at, n)) or [] for x in g]; sha = lambda w: hashlib.sha256(b''.join(x.to_bytes(4, 'little') for x in w)).hexdigest()[:16]
    live = {sha(e['vendor']): e['vendor'] for e in judge.lines(seen)}; C = collections.Counter()
    def typed(v):                                                 # a twin's tree: its shared registers are the draw's constants, a half stays a half
        if v[0] != 'leaf': return (v[0], *map(typed, v[1:]))
        return ('leaf', ('U ' if v[1][0] == 'S' else 'V ') + v[1] + '.' + v[2], 'any' if v[1][0] == 'S' else v[2])
    for s in json.load(open(d + '/spec.json')):
        n = s['name']; w = prog(d, n)
        if not w: r = 'NO PROGRAM'
        elif n in CONTROLS: r = 'right' if w == prog(learn.P + '/learn8', n) else 'WRONG: other words than in learn8'
        elif n in LIVE:
            try: a, b = judge.judge(live[LIVE[n]])[0], [typed(x) for x in judge.judge(w)[0]]; m = judge.same(a, b)
            except judge.No as e: m, r = None, 'not read: %s' % e
            else:
                t = {l: k[1] for k, l in (m or {}).items()}; half = m is not None and all((l.rsplit('.', 1)[1] == 'f32') == (k == 'f32') for l, k in t.items() if l[0] == 'V')
                r = 'right' if half else 'WRONG: %s' % ' ; '.join(judge.show(x) for x in b)
        elif n.startswith('t10_csf'):
            F = lambda x: ('leaf', x, 'f32'); u = ('leaf', 'h', 'lo'); want = [judge.H(('mul', u, judge.H(('mul', F('c%d' % i), F('s%d' % i))))) for i in range(3)] + [judge.H(('mul', F('c3'), F('s3')))]
            try: b = judge.judge(w)[0]; r = 'right' if judge.same(want, [typed(x) for x in b]) is not None else 'WRONG: %s' % ' ; '.join(judge.show(x) for x in b)
            except judge.No as e: r = 'not read: %s' % e
        elif 'dither' in n: q = inner(w); r = 'right' if q == [('add', True)] * 4 else 'WRONG: %s' % q
        else: r = 'no prediction counted'
        C[r.split(':')[0]] += 1; print('%-20s %3d words  %s' % (n, len(w), r))
    print(dict(C))


if __name__ == '__main__':
    if sys.argv[1:2] == ['--package']: make(sys.argv[2])
    elif sys.argv[1:2] == ['--drawn']: drawn(sys.argv[2])
    elif sys.argv[1:2] == ['--twins2']: drawn(sys.argv[2], 2)
    elif sys.argv[1:2] == ['--twins3']: drawn(sys.argv[2], 3)
    elif sys.argv[1:2] == ['--twins4']: drawn(sys.argv[2], 4)
    elif sys.argv[1:2] == ['--score2']: score2(os.path.abspath(sys.argv[2]), sys.argv[3])
    elif sys.argv[1:2] == ['--score-drawn']: score_drawn(os.path.abspath(sys.argv[2]), os.path.abspath(sys.argv[3]))
    elif sys.argv[1:2] == ['--score']: score(os.path.abspath(sys.argv[2]), sys.argv[3])
    else:
        import tempfile
        L = frag10(); print(len(L), 'shaders; failures:', gen.compile_all(L, tempfile.mkdtemp(), jobs=2))
