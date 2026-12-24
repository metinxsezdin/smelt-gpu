#!/usr/bin/env python3
"""Capture package capblur: four functions of iOS's blur in our own GLSL, and two probes. Compile only.
usage: gencapblur.py OUTDIR            writes the package (needs GLSLC, NDK; as learn.py)
       gencapblur.py read OUTDIR [-v]  which shaders became the same program; -v: every program's groups. It judges nothing: see pred.txt, READER
 vd_*   variable_blur_downsample (pipeline 8b2161, 4.19 % of run1's binds): 13 texels at a stated level      vc_*  the same with clamped places, level by the derivatives (a1b4e7)
 d4_*   downsample_4 (fb7c74, cb37f0)      d8_*  downsample_8 (e1fcc5, 3adbe2)
   all: every step rounded to half, as iOS's module writes it   arith: in half arithmetic   f32: nothing rounded   _x: each texel through the decoding of XR formats, chosen by a constant
 pt_*, pa_*   a half that is tested against 0 and then used as an f32 limit: a move that tests (operation bits 17 and 49), and the value it hands on (bank bits 1 0 with the third one)"""
import collections, hashlib, inspect, json, os, shutil, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
ARGS = 'format=bgra8 tex=1 texw=4 texh=4 pattern=grad ubo=1 need16=1 natt=2 attfmts=rgba16f dyn=1 c0only=1'
HEAD = '''#version 450
#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require
#extension GL_EXT_shader_16bit_storage : require
layout(set = 0, binding = 0) uniform sampler2D t;
layout(std140, set = 0, binding = 3) uniform U {
%s} u;
layout(location = 0) %sin vec2 uv;
layout(location = 1) noperspective in vec4 col;
layout(location = 0) out vec4 o;
%svoid main() {
%s}
'''
VERT = '''#version 450
layout(push_constant) uniform P { vec2 v[3]; int n; } p;
layout(location = 0) %sout vec2 uv;
layout(location = 1) noperspective out vec4 col;
void main() {
  int t = gl_VertexIndex / 3; vec2 cc = p.v[gl_VertexIndex %% 3];
  float y = ((cc.y + 1.0) * 0.5 + float(t)) / float(p.n) * 2.0 - 1.0;
  gl_Position = vec4(cc.x, y, 0.5, 1.0);
  uv = cc * 0.25 + 0.5;
  col = vec4(cc.x, y, cc.x + y, 1.0) * float(p.n);
}
'''
XR = 'vec4 xr(vec4 x) { return u.f != 0.0 ? clamp(x * 1023.0 - 384.0, vec4(-384.0), vec4(639.0)) * 0.001960784 : x; }\n'
# places in steps of the texel's size: iOS's numbers. T1 to T13 as its function reads them
A, B = '1.960085', '3.920676'
TAPS = [('-' + B, '0.0'), ('-' + A, '-' + A), ('-' + A, '0.0'), ('-' + A, A), ('0.0', '-' + B), ('0.0', '-' + A), ('0.0', '0.0'), ('0.0', A), ('0.0', B), (A, '-' + A), (A, '0.0'), (A, A), (B, '0.0')]
RINGS = [((6, 3, 8, 11), '0.09020996'), ((7,), '0.10546875'), ((4, 2, 10, 12), '0.077087402'), ((5, 1, 9, 13), '0.056335449')]
OUT = []


def job(name, fam, fields, body, helper='', smooth='', why=''):
    OUT.append(dict(name=name, kind='f', fam=fam, frag=HEAD % (fields, smooth, helper, body), vert3=VERT % smooth, args=ARGS, vars={}, attrs={}, held=False, pred=None, twin=None, why=why))


def texels(style, xr, places, read):
    """T1 .. Tn as the style has them"""
    b = ''
    for i, p in enumerate(places):
        s = read % p; s = 'xr(%s)' % s if xr else s
        b += {'all': '  vec4 T%d = vec4(f16vec4(%s));\n', 'arith': '  f16vec4 T%d = f16vec4(%s);\n', 'f32': '  vec4 T%d = %s;\n'}[style] % (i + 1, s)
    return b


def variable(style, xr, clamped):
    H = (lambda x: 'vec4(f16vec4(%s))' % x) if style == 'all' else lambda x: '(%s)' % x; ty = 'f16vec4' if style == 'arith' else 'vec4'
    fields = '  layout(offset = 0) float lod;\n  layout(offset = 4) vec2 s;\n  layout(offset = 12) float f;\n  layout(offset = 16) vec4 r;\n'
    if clamped: fields = fields.replace('  layout(offset = 0) float lod;\n  layout(offset = 4) vec2 s;', '  layout(offset = 0) float z;\n  layout(offset = 4) float sx;\n  layout(offset = 8) float sy;')
    else: fields = fields.replace('  layout(offset = 4) vec2 s;', '  layout(offset = 4) float sx;\n  layout(offset = 8) float sy;')
    at = ['uv + vec2(%s * u.sx, %s * u.sy)' % p for p in TAPS]
    if clamped: at = ['clamp(%s, u.r.xy, u.r.zw)' % p for p in at]
    b = texels(style, xr, at, 'texture(t, %s)' if clamped else 'textureLod(t, %s, u.lod)'); total = None
    for k, (ring, w) in enumerate(RINGS):
        s = 'T%d' % ring[0]
        for i in ring[1:]: s = H('%s + T%d' % (s, i))
        b += '  %s R%d = %s;\n' % (ty, k, H('%s * %s' % (s, w if style != 'arith' else 'float16_t(%s)' % w)))
    b += '  %s S = %s;\n  o = vec4(S + R3);\n' % (ty, H('%s + R2' % H('R0 + R1')))
    job('%s_%s%s' % ('vc' if clamped else 'vd', style, '_x' if xr else ''), 'vc' if clamped else 'vd', fields, b, XR if xr else '')


def down(style, xr, n):
    """h(fma(T, w, before)) from the first texel to the last, then times a half of the draw"""
    fields = '  layout(offset = 0) vec4 a;\n  layout(offset = 16) vec4 b;\n  layout(offset = 64) f16vec4 w;\n  layout(offset = 72) f16vec2 k;\n  layout(offset = 76) float f;\n'
    P = ['u.a.xy', 'u.a.zw', 'u.b.xy', 'u.b.zw']; at = ['uv + %s' % p for p in P] if n == 4 else ['uv + %s * vec2(%s)' % (p, s) for s in ('1.0, 1.0', '1.0, -1.0', '-1.0, 1.0', '-1.0, -1.0') for p in P]
    b = texels(style, xr, at, 'textureLod(t, %s, 0.0)'); W = ['u.w.%s' % c for c in 'xyzw'] if n == 4 else ['0.0625'] * 16; ty = 'f16vec4' if style == 'arith' else 'vec4'; s = None
    for i in range(n):
        w = 'float16_t(%s)' % W[i] if style == 'arith' else 'float(%s)' % W[i]; x = 'T%d * %s' % (i + 1, w) if s is None else 'fma(T%d, %s(%s), S%d)' % (i + 1, ty, w, i)
        b += '  %s S%d = %s;\n' % (ty, i + 1, 'vec4(f16vec4(%s))' % x if style == 'all' else x); s = i
    b += '  o = vec4(%s * S%d);\n' % ('u.k.x' if style == 'arith' else 'float(u.k.x)', n)
    job('d%d_%s%s' % (n, style, '_x' if xr else ''), 'd%d' % n, fields, b, XR if xr else '')


def probes():
    """the shape of iOS's limit in 89802d: a half h that is asked for being above 0, then a limit in f32, in each of the three operands"""
    fields = '  layout(offset = 0) f16vec4 h;\n  layout(offset = 16) vec4 c;\n'
    for k, c in enumerate('xyzw'):
        for nm, h in (('pt', 'texture(t, uv).%s' % c), ('pa', 'float16_t(col.%s) * u.h.%s' % (c, 'yzwx'[k]))):
            b = '  float16_t h = float16_t(%s);\n  vec3 y = col.%s * u.c.x;\n  if (h > float16_t(0.0)) {\n    float m = max(max(y.r, y.g), y.b);\n    if (u.c.y > 0.0) {\n      if (m > float(h)) y *= float(h) / m;\n    } else {\n      y = min(y, vec3(float(h)));\n    }\n    y *= u.c.z;\n  }\n  o = vec4(y, u.c.w);\n' % (h, ('yzw', 'xzw', 'xyw', 'xyz')[k])
            job('%s_%s' % (nm, c), nm, fields, b, smooth='noperspective ', why='a half tested, then used')
            b = '  float16_t h = float16_t(%s);\n  vec3 y = col.%s * u.c.x;\n  o = vec4(h > float16_t(0.0) ? min(y, vec3(float(h))) * float(h) + float(h) : y, 1.0);\n' % (h, ('yzw', 'xzw', 'xyw', 'xyz')[k])
            job('%s_s%s' % (nm, c), nm, fields, b, smooth='noperspective ', why='the same as a choice')


def shaders():
    OUT.clear()
    for s in ('all', 'arith', 'f32'):
        for x in (False, True):
            variable(s, x, False); down(s, x, 4)
        variable(s, False, True); down(s, False, 8)
    variable('all', True, True); down('all', True, 8); probes()
    assert len({x['name'] for x in OUT}) == len(OUT)
    return list(OUT)


PRED = '''Frozen before the run. Nothing is predicted word for word; what is frozen is the bar and what must be shown first by whoever judges.
LIVE, for each function by itself (vd: live program 8b2161; vc: a1b4e7; d4: fb7c74; d8: e1fcc5): a style (all, arith, f32, each with or without _x) is good only if its captured program gives the
  live program's four halves in every one of 200 random cases of texels and weights, for both ways in which a group of three halves may round. One case off, or a program not read: not good.
  EXPECTED: arith or all right for vd and vc, for the live program adds halves; open for d4 and d8; f32 wrong wherever the live program rounds.
READER. There is no reader yet for programs with many texels. Before it may say anything about LIVE it must pass all of these, written down with their numbers:
  1. the live program itself, run by it, stays within 0.004 of iOS's formula on 200 random cases (a half's step at 4.0);
  2. each captured program it judges stays within 0.004 of its own GLSL on 200 random cases;
  3. with one bit of an operand or a result changed in each float group behind the texels, at least 95 % of the programs that still run are called different; every one that passes is looked at
     by hand and must name the same value in another copy;
  4. exchanging two texels of different weight is called different.
  If a first reader fails and a second is written after the captures were seen, both results are reported, as for capmat.
PROBES pt_*, pa_*: the testing move (operation bits 17 and 49) counts as decoded with 3 or more captures of ours in which it stands, from 3 or more registers, and what it says (above 0) explains
  every one of them; the value handed on (bank bits 1 0 with the third one set) with 3 or more captures and all three operands, or it stays refused for the operands not seen. None at all is possible.
'''
README = '''%(name)s (written by pvr/sh/gencapblur.py, NOT run). Own GLSL, %(n)d fragment programs with a small vertex program, %(jobs)d jobs.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in none of push/captri, captri_stop, captri_fstop (checked at
  build).
What for: iOS's blur. variable_blur_downsample is 4.19 %% of run1's binds, the three others here 1 %% together; and two forms of a group that fdec refuses in about 3,000 places of iOS's programs.
Needs shaderFloat16, uniform 16-bit storage, independentBlend and dynamic rendering (learn8, cappath and capmat had them). Without one a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=N bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/%(name)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/%(name)s --phone /data/local/tmp/smelt%(name)s
Time: about %(sec)d s (0.7 s a shader, from learn3; programs with 16 texels may take longer).
After the run:  grep -l "C0ONLY" out/*.out | wc -l  must print %(n)d
'''


def main(d):
    import gen, learn
    d = os.path.abspath(d); name = os.path.basename(d); S = shaders()
    if os.path.isdir(d + '/out') and os.listdir(d + '/out'): raise SystemExit(d + '/out exists: already run')
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/push/lists')
    bad = gen.compile_all(S, d + '/push'); shutil.move(d + '/push/src', d + '/src')
    if bad: print('COMPILE FAILURES:', *bad[:10], sep='\n  '); return 1
    learn.package(d, name, [], S); json.dump(S, open(d + '/spec.json', 'w'), indent=0)
    h = lambda b: hashlib.sha256(b).hexdigest()
    open(d + '/pred.txt', 'w').write(PRED + ''.join('SHADER %s %s\n' % (x['name'], h(x['frag'].encode())) for x in S))
    open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % h(open(d + '/pred.txt', 'rb').read()))
    jobs = sum(1 for l in open(d + '/jobs.txt') if not l.startswith('#'))
    open(d + '/README.txt', 'w').write(README % dict(name=name, n=len(S), jobs=jobs, sec=round(0.7 * len(S) + 10)))
    print('%s: %d shaders in %d jobs' % (d, len(S), jobs)); return 0


def read(d, verbose):
    import learn
    if open(d + '/pred.sha256').read().split()[0] != hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest(): raise SystemExit('pred.txt is not the frozen one')
    same = collections.defaultdict(list)
    for x in json.load(open(d + '/spec.json')):
        p = '%s/out/%s.va.ta3d' % (d, x['name'])
        if not os.path.exists(p): print('NO DUMP', x['name']); continue
        G = tuple(tuple(g) for g in learn.program(p)); same[G].append(x['name'])
        if verbose: print(x['name'], sum(map(len, G)), 'words'); print('\n'.join('    ' + ' '.join('%08x' % w for w in g) for g in G))
    for G, n in same.items(): print('%5d words: %s' % (sum(map(len, G)), ', '.join(n)))


if __name__ == '__main__':
    if len(sys.argv) > 2 and sys.argv[1] == 'read': sys.exit(read(os.path.abspath(sys.argv[2]), '-v' in sys.argv))
    if len(sys.argv) != 2: raise SystemExit(__doc__)
    sys.exit(main(sys.argv[1]))
