#!/usr/bin/env python3
"""Capture package capcopy: two of iOS's functions that read the picture in place, in our own GLSL, for draws whose uniforms' byte 153 is 0 (no gamma tables). Compile only.
usage: gencapcopy.py OUTDIR [keep]    writes the package; `keep`: the second one, capkeep (below) (needs the NDK; the control is capmat's shader `all`, from $PVRSP/capmat/src)
 cp_*   4d2ac5 (2.68 % of run1's binds): colour 0, scaled twice, into colour 1       rr_*   3f294e (1.71 %): colour 0 over colour 1 by the coverage of a rounded rectangle, scaled, into colour 0
   all: every step rounded to half, as iOS's modules are written   pre: the same, marked `precise` (NoContraction), as they are too   arith: in half arithmetic
   cp .._g: with iOS's guard against infinities and NaN, .._n: without it (colour 0 is BGRA8, and the two factors are checked for each draw)
capcopy ran on 2026-12-24: the control is the older tool's program word for word, and no form is iOS's: without the tables the vendor leaves out the rounding between the two factors (cp) and that of the
 colour below before the mix (rr). iOS's programs keep both, for a table needs a half. capkeep asks for just these roundings, each in three ways:
   k1: through packHalf2x16 and back   k2: the step behind it in half arithmetic, so that its operand must be a half   k3: through the 16 bits of the half as a whole number
   rr .._f: the last mix in f32, rounded once at the end; .._c: dFdx and dFdy coarse instead of fine"""
import hashlib, inspect, json, os, shutil, subprocess, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); LEARN = os.path.join(HERE, '..', 'tools', 'learn'); sys.path[:0] = [LEARN, os.path.join(HERE, '..', 'tools')]
HEAD = '''#version 450
#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require
#extension GL_EXT_shader_16bit_storage : require
#extension GL_EXT_shader_explicit_arithmetic_types_int16 : enable
layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput c0;
layout(input_attachment_index = 1, set = 0, binding = 5) uniform subpassInput c1;
layout(std140, set = 0, binding = 3) uniform U {
  layout(offset = 0) vec4 r;
  layout(offset = 144) f16vec2 s;
  layout(offset = 148) f16vec2 t;
  layout(offset = 192) vec4 b;
} u;
layout(location = 0) noperspective in vec2 uv;
layout(location = 1) noperspective in vec4 col;
layout(location = %d) out vec4 o;
#define F(x) uintBitsToFloat(x)
void main() {
%s}
'''
VERT = '''#version 450
layout(push_constant) uniform P { vec2 v[3]; int n; } p;
layout(location = 0) noperspective out vec2 uv;
layout(location = 1) noperspective out vec4 col;
void main() {
  int t = gl_VertexIndex / 3; vec2 cc = p.v[gl_VertexIndex % 3];
  float y = ((cc.y + 1.0) * 0.5 + float(t)) / float(p.n) * 2.0 - 1.0;
  gl_Position = vec4(cc.x, y, 0.5, 1.0);
  uv = cc * 0.25 + 0.5;
  col = vec4(cc.x, y, cc.x + y, 1.0) * float(p.n);
}
'''
S = []


def job(name, masks, text, why): S.append(dict(name=name, masks=masks, frag=text, vert3=VERT, why=why))


def copy(style, guard):
    p = 'precise ' if style == 'pre' else ''
    if style == 'arith':
        b = '  f16vec4 d = f16vec4(subpassLoad(c0));\n  f16vec4 e = f16vec4(d.rgb * u.s.x, d.a);\n'
        if guard: b += '  float16_t n = e.r + e.g + e.a + e.b;\n  bool k = (packHalf2x16(vec2(float(n), 0.0)) & 0x7c00u) == 0x7c00u, a = (packHalf2x16(vec2(float(e.a), 0.0)) & 0x7c00u) == 0x7c00u;\n  e = mix(e, f16vec4(0.0hf, 0.0hf, 0.0hf, a ? 1.0hf : e.a), bvec4(k));\n'
        b += '  o = vec4(u.t.x * e.rgb, e.a);\n'
    else:
        b = '  vec4 d = vec4(f16vec4(subpassLoad(c0)));\n  %svec4 e = vec4(vec3(f16vec3(d.rgb * float(u.s.x))), d.a);\n' % p
        if guard: b += ('  %sfloat n = float(float16_t(e.r + e.g));\n  n = float(float16_t(n + e.a));\n  n = float(float16_t(n + e.b));\n  bool k = (packHalf2x16(vec2(n, 0.0)) & 0x7c00u) == 0x7c00u, a = (packHalf2x16(vec2(e.a, 0.0)) & 0x7c00u) == 0x7c00u;\n'
                        '  e = mix(e, vec4(0.0, 0.0, 0.0, a ? 1.0 : e.a), bvec4(k));\n') % p
        b += '  %svec3 q = vec3(f16vec3(float(u.t.x) * e.rgb));\n  o = vec4(q, e.a);\n' % p
    job('cp_%s_%s' % (style, 'g' if guard else 'n'), '0f0', HEAD % (1, b), 'the copy')


def shape(style, mixed, fine):
    """iOS's continuous corner: a polynomial of the smaller over the larger distance, and another circle for the corner itself; the coverage is a half"""
    p = 'precise ' if style == 'pre' else ''; w = 'fwidthFine' if fine else 'fwidthCoarse'
    b = '''  P vec2 a = abs(clamp(uv, u.b.xy, u.b.zw));
  P float l = sqrt(dot(a, a)), hi = max(a.x, a.y), lo = min(a.x, a.y);
  P float q = clamp(lo / hi, 0.0, 1.0); q = hi == 0.0 ? 0.0 : q;
  P float k = (F(0x4049fc11u) - q * F(0x3f6d11e0u)) * q;
  k = (k + F(0xc06909c0u)) * q;
  k = (k + F(0x3fa24ecfu)) * q;
  k = q * q * (k + F(0x3e897ce5u));
  P float far = (l + 1.0) + -1.0 / (1.0 - k);
  P vec2 c = max(vec2(0.0), a * F(0x3fc3ab4bu) + F(0xbf075697u));
  P float near = sqrt(dot(c, c)) * F(0x3f277765u) + F(0x3eb11136u);
  P float d = float(float16_t(mix(far, near, a.y > a.x ? u.r.x : u.r.y) - 1.0));
  P float g = float(float16_t(clamp(0.5 - d / max(FW(d + 1.0), F(0x38d1b717u)), 0.0, 1.0)));
'''.replace('  P ', '  ' + p).replace('FW', w)
    if style == 'arith':
        b += '  f16vec4 x = f16vec4(subpassLoad(c0)), y = f16vec4(subpassLoad(c1));\n  x.rgb *= u.t.y; y.rgb *= u.s.y;\n  f16vec4 z = mix(y, x, float16_t(g));\n  o = vec4(u.t.x * z.rgb, z.a);\n'
    else:
        b += '  vec4 x = vec4(f16vec4(subpassLoad(c0))), y = vec4(f16vec4(subpassLoad(c1)));\n  %svec3 xs = vec3(f16vec3(float(u.t.y) * x.rgb)), ys = vec3(f16vec3(y.rgb * float(u.s.y)));\n' % p
        z = 'mix(vec4(ys, y.a), vec4(xs, x.a), g)'
        b += '  %svec4 z = %s;\n  %svec3 s = vec3(f16vec3(float(u.t.x) * z.rgb));\n  o = vec4(s, z.a);\n' % (p, z if mixed else 'vec4(f16vec4(%s))' % z, p)
    job('rr_%s%s%s' % (style, '_f' if mixed else '', '' if fine else '_c'), 'f00', HEAD % (0, b), 'the shape')


def shaders():
    S.clear(); job('ctl_all', 'f00', open(os.path.join(os.environ['PVRSP'], 'capmat/src/all.frag')).read(), 'the control: capmat made the same shader with the older tool')
    for s in ('all', 'pre', 'arith'):
        for g in (True, False): copy(s, g)
    for s in ('all', 'pre'):
        for m in (False, True): shape(s, m, True)
    shape('arith', False, True); shape('all', True, False); shape('pre', False, False)
    assert len({x['name'] for x in S}) == len(S); return S


def keep():
    """capkeep: the same two functions, with the one rounding asked for"""
    S.clear(); job('ctl_all', 'f00', open(os.path.join(os.environ['PVRSP'], 'capmat/src/all.frag')).read(), 'the control'); P = lambda x: 'unpackHalf2x16(packHalf2x16(%s))' % x
    three = lambda v: 'vec3(%s, %s.x)' % (P(v + '.rg'), P('vec2(%s.b, 0.0)' % v)); bits = 'vec3(uint16BitsToFloat16(float16BitsToUint16(f16vec3(%s))))'
    D = '  vec4 d = subpassLoad(c0);\n'
    for k, b in (('k1', '  vec3 q = d.rgb * float(u.s.x);\n  vec3 e = %s;\n  o = vec4(float(u.t.x) * e, d.a);\n' % three('q')),
                 ('k1h', '  vec3 q = d.rgb * float(u.s.x);\n  vec3 e = %s;\n  o = vec4(vec3(f16vec3(float(u.t.x) * e)), d.a);\n' % three('q')),
                 ('k2', '  f16vec3 e = f16vec3(d.rgb * float(u.s.x));\n  o = vec4(vec3(u.t.x * e), d.a);\n'),
                 ('k3', '  vec3 e = %s;\n  o = vec4(vec3(f16vec3(float(u.t.x) * e)), d.a);\n' % (bits % 'd.rgb * float(u.s.x)'))): job('cp_' + k, '0f0', HEAD % (1, D + b), 'the copy')
    shape('all', True, True); A = S.pop()['frag']; i = A.index('  vec4 x = '); top, T = A[:i], '  vec4 x = subpassLoad(c0), y = vec4(f16vec4(subpassLoad(c1)));\n  vec3 xs = float(u.t.y) * x.rgb, w = y.rgb * float(u.s.y);\n'
    E = '  vec4 z = mix(vec4(ys, y.a), vec4(xs, x.a), g);\n  o = vec4(vec3(f16vec3(float(u.t.x) * z.rgb)), z.a);\n}\n'; G = 'float g = float(float16_t(clamp('; assert top.count(G) == 1
    for n, t in (('', top), ('_g', top.replace(G, 'float g = float((clamp('))):              # _g: the coverage as f32, as the live program seems to have it
        for k, b in (('k1', '  vec3 ys = %s;\n' % three('w')), ('k2', '  f16vec3 yh = f16vec3(w);\n  vec3 ys = vec3(yh * 1.0hf + 0.0hf);\n'), ('k3', '  vec3 ys = %s;\n' % (bits % 'w'))):
            job('rr_%s%s' % (k, n), 'f00', t + T + b + E, 'the shape')
    return S


PRED = '''Frozen before the run.
CONTROL: ctl_all has, word for word but for the registers its constants lie in, the program capmat's `all` has. If not, the tool pvr/tools/learn/capown.c does something else than the older one, and
  nothing of the rest is judged before that is explained.
WHAT IS COMPARED: a captured program's expressions, every rounding in them, with the live program's on the way it takes when byte 153 of buffer 1 is 0 (live programs 4d2ac5 and 3f294e). By a reader
  that runs both as expressions, not numbers. Before it may judge it must have said, on programs captured before today: capmat `all` and `live`: the same as the live program 89802d; capmat `f32` and
  the matrix as floats: another; and of 89802d with one bit of an operand or a result changed in each float group: another, in at least 95 % of those that still run, each exception looked at by hand.
GOOD, for each function by itself: one style whose expressions are the live program's in all four channels. EXPECTED: cp: all or pre; rr: the mix rounded once at the end (_f), fine derivatives.
  For cp the guard's own groups (whole numbers) are not read: cp_*_n is taken only with colour 0 in BGRA8 and both factors checked for each draw, and what must be the live program's is all but the guard.
NOT GOOD: any difference; then the difference is reported, not a repair of the reader, unless both results are given.
'''
README = '''capcopy (written by pvr/sh/gencapcopy.py, NOT run). Own GLSL, %(n)d fragment programs with a small vertex program, one job.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in neither push/captri nor push/captri_fstop (checked at build).
What for: iOS's 4d2ac5 (2.68 %% of run1's binds) and 3f294e (1.71 %%), which read the picture in place; without the gamma tables, which none of their 6,270 recorded draws uses.
New here: push/captri_fstop is pvr/tools/learn/capown.c, a small program of ours: three colours as iOS has them, all readable in place. Needs dynamicRenderingLocalRead, shaderFloat16, uniform 16-bit
  storage and independentBlend (capmat had them all). Without one a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=%(n)d bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/capcopy --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/capcopy && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/capcopy --phone /data/local/tmp/smeltcapcopy
Time: about %(sec)d s.
After the run:  grep -l "OWN masks" out/*.out | wc -l  must print %(n)d
'''


PRED2 = '''Frozen before the run. It follows capcopy, whose bar no form met.
CONTROL: ctl_all has, word for word, the program capmat's `all` has (as in capcopy).
COPY (cp_*). What counts is arithmetic, over all 256 values a channel of colour 0 can have, with iOS's two factors 1.0859375 and 0.92138671875: GOOD is a form whose program gives the live program's half,
  h(t h(s d)), for every one of them, alpha unchanged. capcopy's forms miss 63 of 256. Read as an expression by pvr/tools/learn/symrun.py, whose tests are passed (capmat's programs, 1,467 changed ones).
SHAPE (rr_*). GOOD: the expression of the colours is the live program's, h(t (y' + (x' - y') g)) with y' = h(s1 c1) and x' = s0 c0 not rounded, and the coverage g is made by the live program's
  expression. One thing stays an assumption: in the live program g lies in a place that is written again before its use, as far as it can be read; that it survives is not shown by this package.
EXPECTED: k1 and k3 keep the rounding; k2 perhaps. A feature that is missing (whole numbers of 16 bits, for k3) makes that shader FAIL, not the run.
NOT GOOD: any difference; it is reported, not repaired.
'''


def main(d, second=False):
    import glob
    ndk = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865'); cc = glob.glob(ndk + '/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android33-clang')[0]; gl = glob.glob(ndk + '/shader-tools/*/glslc')[0]
    d = os.path.abspath(d); L = keep() if second else shaders(); global README
    if second: README = README.replace('capcopy', 'capkeep').replace('gencapkeep.py', 'gencapcopy.py')
    if os.path.isdir(d + '/out') and os.listdir(d + '/out'): raise SystemExit(d + '/out exists: already run')
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/push/lists'); os.makedirs(d + '/push/stub'); os.makedirs(d + '/src')
    for s in L:
        t = '%s/push/tex/%s' % (d, s['name']); os.makedirs(t)
        for e, k in (('vert', 'vert3'), ('frag', 'frag')):
            f = '%s/src/%s.%s' % (d, s['name'], e); open(f, 'w').write(s[k])
            subprocess.run([gl, '--target-env=vulkan1.1', '-o', '%s/tri.%s.spv' % (t, e), f], check=True); subprocess.run([os.path.dirname(gl) + '/spirv-val', '--target-env', 'vulkan1.1', '%s/tri.%s.spv' % (t, e)], check=True)
        # The control is the very file capmat had.
        if s['name'] == 'ctl_all': shutil.copy2(os.path.join(os.environ['PVRSP'], 'capmat/push/tex/all/tri.frag.spv'), t + '/tri.frag.spv')
    W = [cc, '-O2', '-s', '-Wall', '-Wextra', '-Werror'] + ['-Wno-' + x for x in ('unused-parameter', 'missing-field-initializers', 'unused-variable', 'unused-but-set-variable', 'unused-function', 'unused-value')]
    for a in (['captri', 'learncap.c', '-lvulkan'], ['captri_fstop', 'capown.c', '-lvulkan'], ['vastop.so', 'vastop.c', '-shared', '-fPIC']):
        subprocess.run(W + ['-o', d + '/push/' + a[0], os.path.join(LEARN, a[1])] + a[2:], check=True)
        if 'vkQueueSubmit' in subprocess.run([os.path.dirname(cc) + '/llvm-nm', '-D', d + '/push/' + a[0]], capture_output=True, text=True, check=True).stdout: raise SystemExit(a[0] + ' can submit')
    for x in ('vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy2(os.path.join(os.environ['PVRSP'], 'capmat/push', x), d + '/push/' + x)
    for x in ('tri.vert.spv', 'tri.frag.spv'): open(d + '/push/stub/' + x, 'wb').close()       # runcap.py's placeholders
    open(d + '/push/lists/Lf00.txt', 'w').write(''.join('f %s masks=%s dir=tex/%s\n' % (s['name'], s['masks'], s['name']) for s in L)); open(d + '/jobs.txt', 'w').write('Lf00 plain list=lists/Lf00.txt dir=stub\n')
    json.dump(L, open(d + '/spec.json', 'w'), indent=0); h = lambda b: hashlib.sha256(b).hexdigest()
    open(d + '/pred.txt', 'w').write((PRED2 if second else PRED) + ''.join('SHADER %s %s %s\n' % (s['name'], s['masks'], h(s['frag'].encode())) for s in L)); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % h(open(d + '/pred.txt', 'rb').read()))
    open(d + '/README.txt', 'w').write(README % dict(n=len(L), sec=len(L) + 8)); print('%s: %d shaders' % (d, len(L)))


if __name__ == '__main__':
    if len(sys.argv) not in (2, 3) or sys.argv[2:] not in ([], ['keep']): raise SystemExit(__doc__)
    main(sys.argv[1], len(sys.argv) == 3)
