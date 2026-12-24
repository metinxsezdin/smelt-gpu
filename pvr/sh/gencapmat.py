#!/usr/bin/env python3
"""Capture package capmat: iOS's colour matrix (fixed_frag_lph_cph 89802d, 9.11 % of run1's binds; 2a7a41, ab60de: 0.74 %) in our own GLSL and our own data layout. Compile only.
usage: gencapmat.py OUTDIR            writes the package (needs GLSLC, NDK; as learn.py)
       gencapmat.py read OUTDIR [-v]  scores the frozen predictions on OUTDIR/out; -v: every program's groups
The function: e = (q * d.rgb, d.a) of colour 0 as it is; e.rgb / e.a through a 4x5 matrix of halves; its alpha a held to 0..1 and multiplied in; times one texel's alpha; if a limit is set,
the colours over alpha held under it, all three scaled or each cut; over e; times a half.
 all_*    every step rounded to half, as iOS's module writes it          arith_*  the matrix in half arithmetic, nothing else rounded
 live_*   rounded where the vendor's live program rounds: the matrix's products and sums     f32_*  nothing rounded
 *_x      the texel through the decoding of XR formats, chosen by a constant, as in iOS's module (twins4)
 *_none, *_scale, *_cut   one path of the limit alone      *_c   the matrix as 24 floats in place of packed halves      *_col  times the vertex colour's alpha (2a7a41)
 *_red    the texel's red for its alpha (ab60de)"""
import concurrent.futures, hashlib, inspect, itertools, json, multiprocessing, os, random, shutil, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import matrun as m
SP = os.environ.get('PVRSP', '')
ARGS = 'format=bgra8 tex=1 texw=4 texh=4 pattern=grad ubo=1 ubo2=1 need16=1 natt=3 attfmts=rgba16f,r32f inatt=1 inattk=0 dyn=2 c0only=1'
HEAD = '''#version 450
#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require
#extension GL_EXT_shader_16bit_storage : require
layout(set = 0, binding = 0) uniform sampler2D t;
layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput ip;
layout(set = 0, binding = 4) uniform B2 { float bias; float k; } u2;
layout(std140, set = 0, binding = 3) uniform U {
%s} u;
layout(location = 0) noperspective in vec2 uv;
layout(location = 1) noperspective in vec4 col;
layout(location = 0) out vec4 o;
%svoid main() {
'''
PACKED = ''.join('  layout(offset = %d) f16vec4 m%d;\n' % (8 * k, k) for k in range(5)) + '  layout(offset = 40) f16vec2 l;\n  layout(offset = 44) f16vec2 q;\n  layout(offset = 48) float f;\n'
FLOATS = ''.join('  layout(offset = %d) vec4 m%d;\n' % (16 * k, k) for k in range(5)) + '  layout(offset = 80) vec2 l;\n  layout(offset = 88) vec2 q;\n  layout(offset = 96) float f;\n'
XR = 'float xr(float x) { return u.f != 0.0 ? clamp(x * 1023.0 - 384.0, -384.0, 639.0) * 0.001960784 : x; }\n'
E = '0.00010001659393310547'
OUT = []


def job(style, xr=False, limit='full', floats=False, col=False, red=False):
    R = lambda x, n: ('float(float16_t(%s))' if n == 1 else 'vec%d(f16vec%d(%%s))' % (n, n)) % x
    all_ = lambda x, n: R(x, n) if style == 'all' else x                    # a step only iOS's module rounds
    mat = lambda x: R(x, 4) if style in ('all', 'live') else x
    s = 'texture(t, uv, u2.bias).%s' % ('r' if red else 'a'); s = all_('xr(%s)' % s if xr else s, 1)
    if col: s = all_('%s * %s' % (s, all_('col.a', 1)), 1)
    b = 'vec4 d = %s;\n  float s = %s;\n  vec4 e = vec4(%s, d.a);\n  vec3 n = %s;\n' % (all_('subpassLoad(ip)', 4), s, all_('d.rgb * u.q.y', 3), all_('e.rgb / max(e.a, %s)' % E, 3))
    if style == 'arith': b += '  f16vec4 h = f16vec4(n.x * u.m0) + f16vec4(n.y * u.m1) + f16vec4(n.z * u.m2) + f16vec4(e.a * u.m3) + u.m4;\n  vec4 r = vec4(h);\n'
    else:
        b += '  vec4 r = %s;\n' % mat('n.x * vec4(u.m0)')
        for k, x in ((1, 'n.y'), (2, 'n.z'), (3, 'e.a')): b += '  r = %s;\n' % mat('r + %s' % mat('%s * vec4(u.m%d)' % (x, k)))
        b += '  r = %s;\n' % mat('r + vec4(u.m4)')
    b += '  float al = clamp(r.a, 0.0, 1.0);\n  vec4 p = %s;\n' % all_('vec4(%s, al) * s' % all_('r.rgb * al', 3), 4)
    y = '    vec3 y = %s;\n' % all_('p.rgb / max(p.a, %s)' % E, 3)
    scale = '    float x = max(max(y.r, y.g), y.b);\n    if (x > u.l.x) y = %s;\n' % all_('%s * y' % all_('u.l.x / x', 1), 3)
    cut = '    y = clamp(y, -0.75, float(u.l.x));\n'; back = '    p.rgb = %s;\n' % all_('y * p.a', 3)
    if limit == 'full': b += '  if (u.l.x > 0.0) {\n' + y + '    if (u.l.y > 0.0) {\n' + scale + '    } else {\n' + cut + '    }\n' + back + '  }\n'
    elif limit != 'none': b += '  {\n' + y + (scale if limit == 'scale' else cut) + back + '  }\n'
    b += '  float g = %s;\n  vec4 c = %s;\n  c.a = clamp(c.a, 0.0, 1.0);\n  o = vec4(%s, c.a);\n}\n' % (all_('1.0 - p.a', 1), all_('%s + p' % all_('g * e', 4), 4), all_('u.q.x * c.rgb', 3))
    b = b.replace('* u.q.y', '* float(u.q.y)').replace('u.q.x *', 'float(u.q.x) *') if not floats else b
    name = style + ('_x' if xr else '') + ('' if limit == 'full' else '_' + limit) + ('_c' if floats else '') + ('_col' if col else '') + ('_red' if red else '')
    OUT.append(dict(name=name, kind='f', fam=style, frag=HEAD % (FLOATS if floats else PACKED, XR if xr else '') + '  ' + b, vert3=VERT, args=ARGS, vars={}, attrs={}, held=False, pred=None, twin=None,
                    why=limit, how=dict(limit=limit, floats=floats, col=col)))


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


def shaders():
    OUT.clear()
    for s in ('all', 'arith', 'live', 'f32'):
        for x in (False, True): job(s, x)
    for s in ('all', 'arith', 'live'):
        for l in ('none', 'scale', 'cut'): job(s, limit=l)
        job(s, col=True); job(s, red=True)
    for s in ('all', 'live'): job(s, floats=True); job(s, True, 'none')
    job('arith', True, 'none')
    return list(OUT)


# ---- numbers
def function(v, R):
    d, M, s, eps = v['d'], v['M'], v['s'], m.K38; e = [R(v['qr'] * x) for x in d[:3]]; a = d[3]; n = [R(x / max(a, eps)) for x in e]
    c = [R(R(R(R(R(n[0] * M[0][k]) + R(n[1] * M[1][k])) + R(n[2] * M[2][k])) + R(M[3][k] * a)) + M[4][k]) for k in range(4)]
    al = min(max(c[3], 0.), 1.); p = [R(R(x * al) * s) for x in c[:3]]; pa = R(al * s)
    if v['kind']:
        y = [R(x / max(pa, eps)) for x in p]
        if v['kind'] == 1:
            x = max(y)
            if x > v['lim']: y = [R(R(v['lim'] / x) * z) for z in y]
        else: y = [min(max(z, -.75), v['lim']) for z in y]
        p = [R(z * pa) for z in y]
    o = R(1 - pa); r = [R(R(o * x) + z) for x, z in zip(e + [a], p + [pa])]
    return [R(v['qw'] * x) for x in r[:3]] + [min(max(r[3], 0.), 1.)]


def case(rnd, kind):
    """kind 0: no limit, 1: scaled, 2: cut. d: a premultiplied 8-bit colour; the matrix near one that keeps the colour, or one that
    takes much away, so that the lower end of the cut is reached"""
    q = m.h16; a = rnd.choice([255, 255, rnd.randrange(256), rnd.randrange(8)]); d = [m.r32(rnd.randrange(a + 1) / 255) for _ in range(3)] + [m.r32(a / 255)]
    M = [[q((i == j) + rnd.uniform(-.6, .6)) for j in range(4)] for i in range(3)] + [[q(rnd.uniform(-.2, .2)) for _ in range(3)] + [q(rnd.uniform(.5, 1.2))]] + [[q(rnd.uniform(-.2, .3)) for _ in range(4)]]
    if rnd.random() < .35:
        for k in range(3): M[4][k] = q(rnd.uniform(-3., -.3))
    return dict(d=d, M=M, s=q(rnd.randrange(256) / 255), kind=kind, lim=q(rnd.uniform(.3, 1.5)) if kind else 0., mode=1. if kind == 1 else 0., qr=q(rnd.choice([1., rnd.uniform(.5, 1.5)])), qw=q(rnd.choice([1., rnd.uniform(.5, 1.)])))


def pair(a, b): return m.hb(a) | m.hb(b) << 16


def matrix(v): return [w for r in v['M'] for w in (pair(r[0], r[1]), pair(r[2], r[3]))]


def out(R): return R[0], R[1]


class Live:
    """89802d's live program behind the tile's mark; where the loads put what (read, and shown by the numbers: three paths within a rounding of iOS's function)"""
    def __init__(self, words):
        self.P = m.parse(words); self.b = next(i for k, _, i in self.P if k == 'tile'); self.cut = next(i for k, d, i in self.P if k == 'other' and i > self.b and d.startswith('0005014e'))
        self.halves = (17, 'lo') in m.unwritten(self.P, self.b)
    def __call__(self, v, twice, rcp):
        R = {i: m.fb(x) for i, x in enumerate(v['d'])}; W = matrix(v)
        for r, k in ((12, 0), (4, 1), (6, 2), (8, 3), (10, 4)): R[r], R[r + 1] = W[2 * k:2 * k + 2]
        R[17] = pair(v['s'], 0) if self.halves else m.fb(v['s']); R[19] = pair(v['qr'], 0); R[21] = pair(v['lim'], v['mode'])
        S = {72: m.fb(m.K38), 73: m.fb(-.75)}
        R = m.run([x for x in self.P if x[2] < self.cut], R, S, self.b, twice, rcp); R[2] = pair(v['qw'], 0)
        return out(m.run([x for x in self.P if x[2] > self.cut], R, S, self.b, twice, rcp))


class Ours:
    """a captured program of ours: which register holds which channel, where the constants begin and which shared registers behind them hold numbers of the shader itself is found by trying,
    on three cases a path, against the function; one answer or none"""
    NUMBERS = (-0.75, 0.00010001659393310547, 1023.0, -384.0, 639.0, 0.001960784)
    def __init__(self, words, how):
        self.P = m.parse(words); self.b = next(i for k, _, i in self.P if k == 'tile'); self.how = how; self.at = None; self.words = getattr(type(self), 'words', None) or (25 if how['floats'] else 13)
        regs = sorted({n for n, _ in m.unwritten(self.P, self.b)}); S = {o[1] for k, d, i in self.P if k == 'f' and i > self.b for o in (d.get(q) for q in 'ABC') if o and o[0] == 'S'}; n = self.words
        if len(regs) != (6 if how['col'] else 5): raise m.No('inputs in registers %s' % regs)
        kinds = {'full': (0, 1, 2), 'none': (0,), 'scale': (1,), 'cut': (2,)}[how['limit']]; rnd = random.Random(1); C = [case(rnd, k) for k in kinds for _ in range(6)]; found = []
        for base in range(0, 32):
            behind = sorted(S - set(range(base, base + n)))
            if len(behind) > 2 or len(S) == len(behind): continue
            for p, lit in itertools.product(itertools.permutations(regs), itertools.product(self.NUMBERS, repeat=len(behind))):
                self.at = (base, p, dict(zip(behind, lit))); good = True
                for v in C:
                    try: x = self.numbers(v)
                    except (m.No, ArithmeticError, ValueError): good = False; break
                    if max(abs(a - b) for a, b in zip(x, function(v, lambda y: y))) > 0.01: good = False; break
                if good: found.append(self.at)
        if len(found) != 1: raise m.No('%d ways to place the inputs' % len(found))
        self.at = found[0]; self.kinds = kinds
    def numbers(self, v): a, b = self(v, True, 'exact'); return m.bh(a), m.bh(a >> 16), m.bh(b), m.bh(b >> 16)
    def __call__(self, v, twice, rcp):
        base, p, lit = self.at; R = {r: m.fb(x) for r, x in zip(p, v['d'] + [v['s']] + [1.0])}
        W = [m.fb(x) for r in v['M'] for x in r] + [m.fb(v[k]) for k in ('lim', 'mode', 'qw', 'qr')] if self.how['floats'] else matrix(v) + [pair(v['lim'], v['mode']), pair(v['qw'], v['qr'])]
        return out(m.run(self.P, R, {**{base + i: w for i, w in enumerate(W + [0])}, **{k: m.fb(x) for k, x in lit.items()}}, self.b, twice, rcp))


class Placed(Ours):
    """The reader after the first reading, which could place no program (2026-12-24): the vendor makes f32 of the packed halves in a program per draw (read in live_none: scale S0, matrix S1 to
    S16), and only the last row stays packed. So the shared registers are
      scale q.y; the four rows' 16 numbers; the limit, where it is asked for; q.x; the last row's two words, twice; the word of limit and mode, where the mode is asked for;
    and all of the uniforms' words once more as they are loaded. f32_*: the last row as four floats.
    That order is a statement about the vendor's program: it counts only if the program then fits the function on every path, for one placing of the inputs alone, and if no other word of the
    constants does in any of these registers. With floats for constants they stand as they are loaded: the place is tried. The shader's own numbers are read from the capture's memory."""
    def __init__(self, words, how, dump):
        self.P = m.parse(words); self.b = next(i for k, _, i in self.P if k == 'tile'); self.how = how; regs = sorted({n for n, _ in m.unwritten(self.P, self.b)}); self.swap = {}
        used = {o[1] for k, d, i in self.P if k == 'f' and (i > self.b or d['op'] == 'cmp') for o in (d.get(q) for q in 'ABC') if o and o[0] == 'S'}
        if len(regs) != (6 if how['col'] else 5): raise m.No('inputs in registers %s' % regs)
        kinds = {'full': (0, 1, 2), 'none': (0,), 'scale': (1,), 'cut': (2,)}[how['limit']]; rnd = random.Random(1); self.kinds = kinds; C = [case(rnd, k) for k in kinds for _ in range(6)]; found = []
        lit, self.raw = self.numbers_of(dump)
        if how['floats']: self.raw = None
        for base in range(24) if how['floats'] else (0,):
            self.base = base; behind = sorted(used - set(self.shared(C[0])))
            if any(r not in lit for r in behind): continue
            for p in itertools.permutations(regs):
                self.at = (base, p, {r: lit[r] for r in behind})
                if self.fits(C): found.append(self.at)
        if len(found) != 1: raise m.No('%d ways to place the inputs' % len(found))
        self.at = found[0]; self.base = found[0][0]; have = self.shared(C[0]); same = []; C = C + [case(rnd, k) for k in kinds for _ in range(60)]
        for r in sorted(used & set(have)):
            for o in sorted(set(have) - {r}):
                self.swap = {r: o}
                if have[r] != have[o] and self.fits(C): same.append((r, o))
        self.swap = {}
        if same: raise m.No('another word would do in shared registers %s' % same[:4])
    @staticmethod
    def numbers_of(dump):
        """shared register -> f32, from the draw's loads of one to four words (PDS data: address, 0x80, control: words, register << 13) that are not of the uniform buffers"""
        import struct, frag_fields as FF
        B = FF.load_dump(dump); out = {}; raw = None
        for va, x in B:
            if va >> 32 != 0xda: continue
            w = struct.unpack('<%dI' % (len(x) // 4), x)
            for i in range(1, len(w) - 1):
                if w[i] != 0x80: continue
                for c in (w[i + 1], w[i - 2] if i > 1 else 0):          # its control word stands behind it, or before a second address
                    n, r = c & 0xfff, c >> 13 & 0x3fff
                    if c >> 28 in (1, 9) and n in (12, 13) and r >= 32: raw = r
                    if c >> 28 in (1, 9) and 1 <= n <= 4 and r >= 32:
                        v = FF.words(B, w[i - 1] | 0x80 << 32, n)
                        if v:
                            for k, y in enumerate(v): out.setdefault(r + k, m.bf(y))
                        break
        return out, raw
    def fits(self, C):
        for v in C:
            try: x = self.numbers(v)
            except (m.No, ArithmeticError, ValueError): return False
            if max(abs(a - b) for a, b in zip(x, function(v, lambda y: y))) > 0.01: return False
        return True
    def shared(self, v):
        if self.how['floats']: W = [m.fb(x) for r in v['M'] for x in r] + [m.fb(v[k]) for k in ('lim', 'mode', 'qw', 'qr')]; S = {self.base + i: w for i, w in enumerate(W)}
        else:
            w = matrix(v); packed = self.how['style'] != 'f32'; W = [m.fb(v['qr'])] + [m.fb(x) for r in v['M'][:4 if packed else 5] for x in r] + ([] if self.how['limit'] == 'none' else [m.fb(v['lim'])]) + [m.fb(v['qw'])] + (w[8:10] * 2 if packed else []) + [pair(v['lim'], v['mode'])]
            S = dict(enumerate(W))
            if self.raw is not None: S.update({self.raw + k: x for k, x in enumerate(w + [pair(v['lim'], v['mode']), pair(v['qw'], v['qr']), 0])})
        return {**S, **{r: S[o] for r, o in self.swap.items()}}
    def __call__(self, v, twice, rcp):
        _, p, lit = self.at; R = {r: m.fb(x) for r, x in zip(p, v['d'] + [v['s']] + [1.0])}
        return out(m.run(self.P, R, {**self.shared(v), **{k: m.fb(x) for k, x in lit.items()}}, self.b, twice, rcp))


def compare(live, ours, n=60):
    """cases in which all four halves are the same, for both ways of adding three and three reciprocals"""
    rnd = random.Random(9); ok = 0
    for kind in ours.kinds:
        for _ in range(n):
            v = case(rnd, kind); ok += all(live(v, t, c) == ours(v, t, c) for t in (True, False) for c in m.RCP)
    return ok, n * len(ours.kinds)


def live_words():
    for l in open(SP + '/hybrid/vert/livefrag/matrix.tsv'):
        f = l.rstrip('\n').split('\t')
        if f[0] == '89802d': return [int(x, 16) for x in f[3].split()]


PRED = '''Frozen before the run.
LIVE name: the vendor's program for this shader, run from the tile's mark on, gives the four halves of the live program of iOS's 89802d in every one of 60 random cases a path (none, scaled,
  cut), for both ways a group of three halves may round and for three reciprocals (exact, one step up, one step down). pvr/tools/learn/matrun.py is the machine; the live program it is held
  against stays within one rounding of iOS's function on all three paths.
THE BAR: a style (all, arith, live, each with or without _x) is good only if its whole shader (no _none, _scale, _cut) has its LIVE line right. One case off, or a program that cannot be
  read, and it is not. One good style is enough: its captured program is what our compiler is to give.
EXPECTED: arith right; all and live open (cappath dropped such roundings, twins3 kept them); f32 wrong, for the live program adds halves.
_col and _red are the forms of 2a7a41 and ab60de: read with the same inputs, a factor of 1 for the colour.
'''
README = '''%(name)s (written by pvr/sh/gencapmat.py, NOT run). Own GLSL, %(n)d fragment programs with a small vertex program, %(jobs)d jobs.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in none of push/captri, captri_stop, captri_fstop (checked at
  build).
What for: iOS's colour matrix 89802d is 9.11 %% of run1's binds, the largest program that is not ours; 2a7a41 and ab60de are 0.74 %% more. Its live program works partly in halves; a program
  of ours that does not is off by one step in some pixels (SOLVER-NOTES: 221 of 4,000).
Needs shaderFloat16, uniform 16-bit storage, independentBlend and dynamicRenderingLocalRead (learn8 and cappath had them). Without one a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=N bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/%(name)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/%(name)s --phone /data/local/tmp/smelt%(name)s
Time: about %(sec)d s (0.7 s a shader, from learn3).
After the run:  grep -l "LOCAL READ on" out/*.out | wc -l  must print %(n)d,  grep -l "C0ONLY" out/*.out | wc -l  %(n)d; then  python3 pvr/sh/gencapmat.py read $PVRSP/%(name)s
'''


def main(d):
    import gen, learn
    d = os.path.abspath(d); name = os.path.basename(d); S = shaders()
    if os.path.isdir(d + '/out') and os.listdir(d + '/out'): raise SystemExit(d + '/out exists: already run')
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/push/lists')
    bad = gen.compile_all(S, d + '/push'); shutil.move(d + '/push/src', d + '/src')
    if bad: print('COMPILE FAILURES:', *bad[:10], sep='\n  '); return 1
    learn.package(d, name, [], S); json.dump(S, open(d + '/spec.json', 'w'), indent=0)
    open(d + '/pred.txt', 'w').write(PRED + ''.join('LIVE %s\n' % x['name'] for x in S))
    h = lambda f: hashlib.sha256(open(f, 'rb').read()).hexdigest()
    open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % h(d + '/pred.txt'))
    jobs = sum(1 for l in open(d + '/jobs.txt') if not l.startswith('#'))
    open(d + '/README.txt', 'w').write(README % dict(name=name, n=len(S), jobs=jobs, sec=round(0.7 * len(S) + 10)))
    print('%s: %d shaders in %d jobs' % (d, len(S), jobs)); return 0


PLACED = '--first' not in sys.argv                            # --first: the reader the predictions were frozen with


def score(a):
    d, x = a; import learn
    p = '%s/out/%s.va.ta3d' % (d, x['name'])
    if not os.path.exists(p): return x['name'], None, 'no dump', []
    G = [tuple(g) for g in learn.program(p)]; w = [y for g in G for y in g]
    try: o = Placed(w, dict(x['how'], style=x['fam']), p) if PLACED else Ours(w, x['how']); ok, n = compare(Live(live_words()), o); return x['name'], ok == n, '%d of %d; inputs %s' % (ok, n, o.at), G
    except (m.No, ArithmeticError, ValueError) as e: return x["name"], False, "not read: %r" % e, G


def read(d, verbose):
    if open(d + '/pred.sha256').read().split()[0] != hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest(): raise SystemExit('pred.txt is not the frozen one')
    good = []
    with concurrent.futures.ProcessPoolExecutor(4, multiprocessing.get_context('fork')) as ex:
        for name, ok, why, G in ex.map(score, [(d, x) for x in json.load(open(d + '/spec.json'))]):
            print('%-8s %-18s %3d words, %s' % ('right' if ok else 'WRONG', name, sum(map(len, G)), why), flush=True); good += [name] if ok else []
            if verbose: print('\n'.join('    ' + ' '.join('%08x' % y for y in g) for g in G))
    whole = [g for g in good if not any(k in g for k in ('none', 'scale', 'cut', 'col', 'red'))]
    print('good styles:', whole or 'none'); return not whole


if __name__ == '__main__':
    if len(sys.argv) > 2 and sys.argv[1] == 'read': sys.exit(read(os.path.abspath(sys.argv[2]), '-v' in sys.argv))
    if len(sys.argv) != 2: raise SystemExit(__doc__)
    sys.exit(main(sys.argv[1]))
