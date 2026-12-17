#!/usr/bin/env python3
"""Batch cap8: what still blocks iOS pipeline #4 (pvr/TARGET4-NOTES.md section 5): vertex float ALU source banks and group
length, the constant table, packed f16 fragment groups, a real half4 attribute, the varying start word.

usage: gencap8.py CAPDIR [--push-from DIR] [--list]
    writes CAPDIR/{jobs.txt,spec.json,pred.txt,push/c8/<name>/...} for the FIT runs and CAPDIR/blind/{same} for the
    BLIND runs (own CAPDIR, so no glob over CAPDIR/out ever reads a blind dump). captri = pvr/captri3.c built with the NDK
    (--push-from DIR gives captri, vadump_gfx.so, fulllog_gfx.so; default CAPDIR/../c8w/b + CAPDIR/../cap6/push).
    Then: sh/runcap.py CAPDIR --list ; sh/runcap.py CAPDIR/blind --list ; on the phone both with --stop-on-fail.

Our own GLSL (not Apple's code). Every run must PASS: the arithmetic under test goes into a vec4 varying that the
fragment shader copies (smooth highp, a plain move: the picture checks all four results), gl_Position = pos, and the
inputs are the same at every vertex: pos.z = 0.5, pos.w = 1 (R2, R3), the second attribute q = Q2 (a2=1, R4..R7), the
vertex push block u = UV (vpush=1; values in captri3.c) and literals. All values are dyadic, so the results are exact.
Families: B = one op per component, operand kinds R (attribute), S (push constant), K (fragment-table literal),
L (other literal), T (earlier ALU result); N = negations; X = three or more live temps; C = constant scan; M = mat4
forms; H = half4 attribute; F = f16 fragment groups (k25 variants); W = varying count / width / location; Z = control.
"""
import json, math, os, random, shutil, struct, subprocess, sys
from fractions import Fraction
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tools'))

f32 = lambda x: struct.unpack('<f', struct.pack('<f', float(x)))[0]
f16 = lambda x: struct.unpack('<e', struct.pack('<e', float(x)))[0]
UV = [Fraction(3 + 2 * k, 128) for k in range(16)] + [Fraction(37 + 2 * k, 128) for k in range(8)]   # = captri3.c
Q2 = [Fraction(k, 128) for k in (56, 72, 88, 104)]
TABLE = [2.0, 1.0, 0.5, 0.25, 0.125, 0.75]            # fragment table values (0.3 inexact: only in the scan)
LP = [Fraction(k, 32) for k in range(13, 32, 2)]       # other literals 0.40625 .. 0.96875 (none in UV/Q2/table)
COLOUR = 0xc3965a80
C = [f32(((COLOUR >> 8 * i) & 255) / 255) for i in range(4)]
CN = 'xyzw'

# ---- operands: (glsl, value, kind, name) -------------------------------------------------------------------------
def R(name):
    v = {'z': (Fraction(1, 2), 'pos.z'), 'w': (Fraction(1), 'pos.w')}
    if name in v: return ('R', name, v[name][1], v[name][0])
    i = int(name[1]); return ('R', name, 'q.' + CN[i], Q2[i])
def S(i):
    g = 'u.m[%d][%d]' % (i // 4, i % 4) if i < 16 else 'u.%s.%s' % ('ab'[(i - 16) // 4], CN[(i - 16) % 4])
    return ('S', 'u%d' % i, g, UV[i])
def K(x): return ('K', repr(x), lit(x), Fraction(x))
def L(x): return ('L', str(x), lit(float(x)), Fraction(x))
def lit(x):
    s = repr(float(x)); return s if 'e' not in s else '%.9g' % x


def ev(e):
    """exact value of an expression (every op rounds to f32 once; fma rounds once)"""
    if e[0] in 'RSKL': return e[3]
    a = [ev(x) for x in e[1:]]
    r = {'mul': lambda: a[0] * a[1], 'add': lambda: a[0] + a[1], 'sub': lambda: a[0] - a[1],
         'fma': lambda: a[0] * a[1] + a[2], 'nfma': lambda: -(a[0] * a[1]) + a[2], 'neg': lambda: -a[0]}[e[0]]()
    return Fraction(f32(r))


def gl(e):
    if e[0] in 'RSKL': return e[2]
    a = [gl(x) for x in e[1:]]
    return {'mul': '(%s * %s)', 'add': '(%s + %s)', 'sub': '(%s - %s)', 'fma': 'fma(%s, %s, %s)',
            'nfma': 'fma(-%s, %s, %s)', 'neg': '(-%s)'}[e[0]] % tuple(a)


def lab(e):
    """JSON label: leaves [kind, name, value]; ops [op, ...]"""
    if e[0] in 'RSKL': return [e[0], e[1], float(e[3])]
    return [e[0]] + [lab(x) for x in e[1:]]


def unorm8(x, f16r=False):
    y = min(Fraction(1), max(Fraction(0), Fraction(f16(x) if f16r else x)))
    return int(math.floor(y * 255 + Fraction(1, 2)))


def word(b): return sum((v & 255) << 8 * i for i, v in enumerate(b))


RUNS = {}
MAXRUNS = 60
BLINDMIN = 15
VH = '#version 450\nlayout(location = 0) in vec4 pos;\n'
QD = 'layout(location = 1) in vec4 q;\n'
UD = 'layout(push_constant) uniform U { mat4 m; vec4 a; vec4 b; } u;\n'
FMOVE = '#version 450\nlayout(location = 0) in vec4 v;\nlayout(location = 0) out vec4 o;\nvoid main() { o = v; }\n'


def vrun(name, fam, comps, q, blind=False, extra='', args='vb=1 vcomp=4 vpush=1 a2=1', vdecl=None):
    """four component expressions -> varying v (smooth highp), fragment o = v"""
    vals = [ev(c) for c in comps]
    for c, x in zip(comps, vals): assert Fraction(1, 64) <= x <= Fraction(63, 64), (name, gl(c), float(x))
    body = extra + 'v = vec4(%s);\n  gl_Position = pos;' % ', '.join(gl(c) for c in comps)
    vert = VH + (vdecl if vdecl is not None else QD + UD) + 'layout(location = 0) out vec4 v;\nvoid main() {\n  ' + body + '\n}\n'
    RUNS[name] = dict(fam=fam, blind=blind, args=args, q=q, exp=word([unorm8(x) for x in vals]), tol=1, vert=vert, frag=FMOVE,
                      comps=[lab(c) for c in comps], vals=[float(x) for x in vals])


# ---- B: one op per component, operand kinds --------------------------------------------------------------------
RN = ['z', 'w', 'q0', 'q1', 'q2', 'q3']


def tmp(rng):
    """an earlier ALU result: product of an attribute and a push constant (small, so that adds stay below 1)"""
    return ('mul', R(rng.choice(['q0', 'q1', 'q2', 'q3'])), S(rng.randrange(16, 24)))


def operand(kind, rng, used):
    for _ in range(100):
        if kind == 'R': o = R(rng.choice(RN))
        elif kind == 'S': o = S(rng.randrange(24))
        elif kind == 'K': o = K(rng.choice([2.0, 0.5, 0.25, 0.125, 0.75]))
        elif kind == 'L': o = L(rng.choice(LP))
        else: o = tmp(rng)
        if gl(o) not in used: used.add(gl(o)); return o
    raise SystemExit('no operand')


def bcomp(op, kinds, rng):
    for _ in range(2000):
        used = set(); ops = [operand(k, rng, used) for k in kinds]
        if op in ('mul', 'fma', 'nfma') and ops[0][0] in 'KL' and ops[1][0] in 'KL': continue     # literal*literal folds
        if op in ('add', 'sub') and ops[0][0] in 'KL' and ops[1][0] in 'KL': continue
        if op == 'mul' and any(o[0] == 'K' and o[3] == 1 for o in ops): continue
        e = (op,) + tuple(ops)
        try: x = ev(e)
        except ZeroDivisionError: continue
        if Fraction(1, 64) <= x <= Fraction(63, 64): return e
    raise SystemExit('no expression for %s %s' % (op, kinds))


def bfam(prefix, fam, op, kindlist, seed, blind=False, q=''):
    rng = random.Random(seed); out = []
    for i in range(0, len(kindlist), 4):
        ks = kindlist[i:i + 4]
        comps = [bcomp(op if isinstance(op, str) else op[j], k, rng) for j, k in enumerate(ks)]
        n = '%s%d' % (prefix, i // 4)
        vrun(n, fam, comps, q or '%s %s' % (op, ' '.join(''.join(k) for k in ks)), blind)
        out.append(n)
    return out


PAIRS = ['RR', 'RS', 'RK', 'RL', 'RT', 'SS', 'SK', 'SL', 'ST', 'KT', 'LT', 'TT']
bfam('b_mul', 'B', 'mul', PAIRS, 801)
bfam('b_add', 'B', 'add', PAIRS, 802)
FMA = ['RRR', 'RSS', 'SRR', 'SSR', 'RKS', 'SKR', 'RLS', 'LSR', 'RSK', 'SRL', 'TSR', 'RST', 'SKT', 'TTS', 'RRK', 'SSL']
bfam('b_fma', 'B', 'fma', FMA, 803)
bfam('n_sub', 'N', 'sub', ['RR', 'RS', 'LR', 'RK', 'KR', 'LS', 'ST', 'RT'], 804)
bfam('n_nfma', 'N', 'nfma', ['RSR', 'SRS', 'RKS', 'SSL'], 805)
# ---- X: three and four live temps --------------------------------------------------------------------------------
t = [('mul', R('q%d' % i), S(16 + i)) for i in range(4)]
vrun('x_t3', 'X', [('add', t[0], t[1]), ('add', t[1], t[2]), ('add', t[0], t[2]), ('mul', t[0], t[2])], 'three temps live together')
vrun('x_t4', 'X', [('add', t[0], t[3]), ('add', t[1], t[2]), ('add', t[2], t[3]), ('add', t[0], t[1])], 'four temps live together')
# ---- C: constant scan: S * K (S small), 4 values per run; negatives as fma(S, K, R) ---------------------------------
SCAN = [3.0, 1.5, 4.0, 8.0, 16.0, 0.0625, 0.375, 5.0, 6.0, 10.0, 0.1, 0.2, 1 / 3, 0.3, 0.6, 0.9, 32.0, 0.875, 0.625, 1.25,
        2.5, 7.0, 0.03125, 12.0]
NEG = [-1.0, -2.0, -0.5, -0.25]


def kv(x): return ('K', repr(x), lit(x), Fraction(f32(x)))


def scan(name, vals, blind=False):
    comps = []; used = set()
    for x in vals:
        ok = [i for i in range(24) if i not in used and Fraction(1, 64) <= UV[i] * abs(Fraction(f32(x))) <= Fraction(63, 64)]
        if ok: used.add(ok[0]); s = S(ok[0])
        else: s = R('q3')                                  # very small constants: attribute * K
        comps.append(('fma', s, kv(x), R('q3')) if x < 0 else ('mul', s, kv(x)))
    vrun(name, 'C', comps, 'constants ' + ' '.join('%g' % x for x in vals), blind)


for i in range(5): scan('c_scan%d' % i, SCAN[4 * i:4 * i + 4])
scan('c_neg', NEG)
# ---- M: mat4 forms -------------------------------------------------------------------------------------------
vrun('m_uq', 'M', [('fma', S(12 + r), R('q3'), ('fma', S(8 + r), R('q2'), ('fma', S(4 + r), R('q1'), ('mul', S(r), R('q0'))))) for r in range(4)],
     'uniform mat4 * q (16 S x 4 R)')
RUNS['m_uq']['vert'] = RUNS['m_uq']['vert'].replace(RUNS['m_uq']['vert'].split('v = ')[1].split(';')[0], 'u.m * q')
vrun('m_qu', 'M', [('fma', S(4 * r + 3), R('q3'), ('fma', S(4 * r + 2), R('q2'), ('fma', S(4 * r + 1), R('q1'), ('mul', S(4 * r), R('q0')))))
                   for r in range(4)], 'q * uniform mat4 (row form)')
RUNS['m_qu']['vert'] = RUNS['m_qu']['vert'].replace(RUNS['m_qu']['vert'].split('v = ')[1].split(';')[0], 'q * u.m')
LM = [Fraction(k, 64) for k in range(5, 36, 2)]      # 16 distinct literals, none in the table
vrun('m_lit', 'M', [('fma', L(LM[12 + r]), R('q3'), ('fma', L(LM[8 + r]), R('q2'), ('fma', L(LM[4 + r]), R('q1'), ('mul', L(LM[r]), R('q0')))))
                    for r in range(4)], 'literal mat4 (16 distinct non-table values) * q')
RUNS['m_lit']['vert'] = RUNS['m_lit']['vert'].replace('v = ' + RUNS['m_lit']['vert'].split('v = ')[1].split(';')[0],
    'const mat4 M = mat4(%s);\n  v = M * q' % ', '.join(lit(float(x)) for x in LM))
# ---- H: half4 attribute ---------------------------------------------------------------------------------------
HF = '#version 450\nlayout(push_constant) uniform P { layout(offset = %d) %svec4 c; } p;\nlayout(location = 0) out %svec4 o;\n'
RUNS['h_pos16'] = dict(fam='H', blind=False, args='vb=1 vcomp=4 vhalf=1', q='half4 position attribute, o = c', exp=COLOUR, tol=0,
                       vert=VH + 'void main() { gl_Position = pos; }\n', frag=HF % (32, '', '') + 'void main() { o = p.c; }\n', comps=[], vals=[])
RUNS['h_pos32'] = dict(RUNS['h_pos16'], args='vb=1 vcomp=4 vhalf=0', q='control for h_pos16: f32 position, same shaders')


def hq(name, a2, q, blind=False, mul='p.c.x', med=True, cx=0):
    """v = q (attribute 2) noperspective mediump -> o = v * c.x (the #4 shape)"""
    m = 'mediump ' if med else ''
    vert = VH + QD + 'layout(location = 0) noperspective out %svec4 v;\nvoid main() { v = q; gl_Position = pos; }\n' % m
    frag = ('#version 450\nlayout(location = 0) noperspective in %svec4 v;\n' % m + HF.split('\n', 1)[1] % (32, m, m)
            + 'void main() { o = v * %s; }\n' % mul)
    vals = [f32(float(x) * C[cx]) for x in Q2]
    RUNS[name] = dict(fam='H', blind=blind, args='vb=1 vcomp=4 a2=%d' % a2, q=q, exp=word([unorm8(v, med) for v in vals]),
                      tol=2 if med else 1, vert=vert, frag=frag, comps=[], vals=vals)


hq('h_q16', 2, 'half4 attribute -> noperspective mediump varying -> * c.x (the #4 pipeline)')
hq('h_q32', 1, 'h_q16 with an f32 attribute (pair: fetch / conversion difference)')
vrun('h_ar16', 'H', [('fma', R('q%d' % i), S(16 + i), S(20 + i)) for i in range(4)], 'half4 attribute in f32 arithmetic (q * a + b)',
     args='vb=1 vcomp=4 vpush=1 a2=2')
vrun('h_ar32', 'H', [('fma', R('q%d' % i), S(16 + i), S(20 + i)) for i in range(4)], 'h_ar16 with the f32 attribute')
# ---- F: f16 fragment groups (vertex: v = literal vector, noperspective mediump) ------------------------------
KV = [0.375, 0.625, 0.875, 1.0]
KS = 'vec4(0.375, 0.625, 0.875, 1.0)'


def frun(name, fbody, vals, q, blind=False, qual='noperspective mediump ', vbody=None, vdecl=None, fdecl=None, med=True):
    vert = VH + (vdecl or 'layout(location = 0) %sout vec4 v;\n' % qual) + 'void main() { %s gl_Position = pos; }\n' % (vbody or 'v = %s;' % KS)
    m = 'mediump ' if med else ''
    frag = ('#version 450\n' + (fdecl or 'layout(location = 0) %sin vec4 v;\n' % qual)
            + 'layout(push_constant) uniform P { layout(offset = 32) %svec4 c; } p;\nlayout(location = 0) out %svec4 o;\n' % (m, m)
            + 'void main() { %s }\n' % fbody)
    a = [unorm8(v, med) for v in vals]; b = [unorm8(f16(v), True) for v in vals]
    RUNS[name] = dict(fam='F', blind=blind, args='vb=1 vcomp=4', q=q, exp=word(a), tol=max(2, max(abs(x - y) for x, y in zip(a, b))),
                      vert=vert, frag=frag, comps=[], vals=vals)


frun('f_cy', 'o = v * p.c.y;', [f32(k * C[1]) for k in KV], 'k25 with c.y')
frun('f_cz', 'o = v * p.c.z;', [f32(k * C[2]) for k in KV], 'k25 with c.z')
frun('f_c4', 'o = v * p.c;', [f32(k * c) for k, c in zip(KV, C)], 'per-channel v * c')
frun('f_add', 'o = v * 0.5 + p.c.x * 0.25;', [f32(f32(k * 0.5) + f32(C[0] * 0.25)) for k in KV], 'two table constants, add')
frun('f_k5', 'o = v * 0.5;', [k * 0.5 for k in KV], 'table constant 0.5')
frun('f_k375', 'o = v * 0.375;', [k * 0.375 for k in KV], 'non-table constant (k28 in f16)')
frun('f_vv', 'o = v * v;', [k * k for k in KV], 'varying times itself')
frun('f_sw', 'o = v.wzyx * p.c.x;', [f32(k * C[0]) for k in KV[::-1]], 'swizzled varying')
frun('f_sub', 'o = v - p.c.x * 0.25;', [f32(k - f32(C[0] * 0.25)) for k in KV], 'subtract (negate in f16)')
frun('f_fma', 'o = fma(v, p.c.yyyy, p.c.wwww * 0.25);', [f32(k * C[1] + f32(C[3] * 0.25)) for k in KV], 'f16 fma, C from a temp')
frun('f_sm', 'o = v * p.c.x;', [f32(k * C[0]) for k in KV], 'smooth (perspective) mediump * c.x', qual='mediump ')
# ---- W: varying count / width / location (start word, PDS DOUT) -------------------------------------------------
W2 = [0.5, 0.25, 0.75, 0.125]
frun('w_two16', 'o = v * w2;', [f32(a * b) for a, b in zip(KV, W2)], 'two noperspective mediump vec4 varyings',
     vdecl='layout(location = 0) noperspective out mediump vec4 v;\nlayout(location = 1) noperspective out mediump vec4 w2;\n',
     vbody='v = %s; w2 = vec4(0.5, 0.25, 0.75, 0.125);' % KS,
     fdecl='layout(location = 0) noperspective in mediump vec4 v;\nlayout(location = 1) noperspective in mediump vec4 w2;\n')
if 0: frun('w_two32', 'o = v * w2;', [f32(a * b) for a, b in zip(KV, W2)], 'w_two16 highp', med=False,
     vdecl='layout(location = 0) noperspective out vec4 v;\nlayout(location = 1) noperspective out vec4 w2;\n',
     vbody='v = %s; w2 = vec4(0.5, 0.25, 0.75, 0.125);' % KS,
     fdecl='layout(location = 0) noperspective in vec4 v;\nlayout(location = 1) noperspective in vec4 w2;\n')
frun('w_v2h4', 'o = vec4(t, 0.5, 1.0) * 0.5 + h * p.c.x;',
     [f32(f32(a * 0.5) + f32(b * C[0])) for a, b in zip([0.25, 0.75, 0.5, 1.0], KV)], '#15 shape: float2 smooth + half4 noperspective',
     vdecl='layout(location = 0) out vec2 t;\nlayout(location = 1) noperspective out mediump vec4 h;\n',
     vbody='t = vec2(0.25, 0.75); h = %s;' % KS,
     fdecl='layout(location = 0) in vec2 t;\nlayout(location = 1) noperspective in mediump vec4 h;\n')
frun('w_vec2', 'o = vec4(v2 * p.c.x, 0.5, 1.0);', [f32(0.375 * C[0]), f32(0.625 * C[0]), 0.5, 1.0], 'vec2 noperspective mediump varying',
     vdecl='layout(location = 0) noperspective out mediump vec2 v2;\n', vbody='v2 = vec2(0.375, 0.625);',
     fdecl='layout(location = 0) noperspective in mediump vec2 v2;\n')
# ---- Z: control (cap7 k30 through captri3, no new option: dump must equal cap7's) --------------------------------
MAT = 'mat4(1.0, 0.0, 0.0, 0.0,  0.0, 1.0, 0.0, 0.0,  3.0, -3.0, 0.25, 0.5,  -1.5, 1.5, 0.375, 0.75)'
frun('z_k30', 'o = v * p.c.x;', [f32(k * C[0]) for k in KV], 'control: cap7 k30 GLSL, captri3 without new options',
     vbody='const mat4 M = %s; v = %s;' % (MAT, KS), vdecl='layout(location = 0) noperspective out mediump vec4 v;\n')
import gentarget4                                       # the exact cap7 GLSL of k30
RUNS['z_k30'].update(vert=gentarget4.R['k30_t4']['vert'], frag=gentarget4.R['k30_t4']['frag'], exp=gentarget4.R['k30_t4']['exp'],
                     tol=gentarget4.R['k30_t4']['tol'])
RUNS['z_k30']['fam'] = 'Z'
# ---- BLIND: new combinations of the fitted factors (no dump opened before the rules are committed) --------------
bfam('xb_mul', 'B', 'mul', ['RS', 'SL', 'TS', 'KR'], 901, blind=True)
bfam('xb_mul1', 'B', 'mul', ['RK', 'SS', 'LR', 'TT'], 906, blind=True)
bfam('xb_add', 'B', 'add', ['SR', 'LR', 'TK', 'ST'], 902, blind=True)
bfam('xb_fma', 'B', 'fma', ['SRS', 'RSR', 'LRS', 'SKS', 'RRS', 'SSS', 'TRS', 'KSR'], 903, blind=True)
bfam('xb_mix', 'B', ('mul', 'add', 'fma', 'sub'), ['SS', 'RL', 'SRK', 'RS'], 904, blind=True)
bfam('xb_neg', 'N', ('sub', 'nfma', 'sub', 'nfma'), ['LR', 'SSR', 'ST', 'RSL'], 905, blind=True)
scan('xb_scan', [0.125, 3.0, 0.75, 4.0], blind=True)
vrun('xb_maff', 'M', [('fma', S(12 + r), R('q3'), ('fma', S(8 + r), R('q2'), ('fma', S(4 + r), R('q1'), ('fma', S(r), R('q0'), S(20 + r)))))
                      for r in range(4)], 'affine: u.m * q + u.b', blind=True)
RUNS['xb_maff']['vert'] = RUNS['xb_maff']['vert'].replace('v = ' + RUNS['xb_maff']['vert'].split('v = ')[1].split(';')[0], 'v = u.m * q + u.b')
vrun('xb_x3', 'X', [('add', t[3], t[1]), ('add', t[0], t[3]), ('mul', t[1], t[3]), ('add', t[0], t[1])], 'temps, other order', blind=True)
frun('xb_fcw', 'o = v * p.c.w;', [f32(k * C[3]) for k in KV], 'k25 with c.w', blind=True)
frun('xb_fk', 'o = v.yxwz * 0.25;', [k * 0.25 for k in (KV[1], KV[0], KV[3], KV[2])], 'swizzle and table constant', blind=True)
frun('xb_fsm', 'o = v * p.c.y;', [f32(k * C[1]) for k in KV], 'smooth mediump * c.y', blind=True, qual='mediump ')
hq('xb_hq', 2, 'half4 attribute -> varying, * c.y', blind=True, mul='p.c.y', cx=1)
frun('xb_two', 'o = v * w2;', [f32(a * b) for a, b in zip(W2, KV)], 'two mediump varyings, values exchanged', blind=True,
     vdecl='layout(location = 0) noperspective out mediump vec4 v;\nlayout(location = 1) noperspective out mediump vec4 w2;\n',
     vbody='v = vec4(0.5, 0.25, 0.75, 0.125); w2 = %s;' % KS,
     fdecl='layout(location = 0) noperspective in mediump vec4 v;\nlayout(location = 1) noperspective in mediump vec4 w2;\n')

PRED = """cap8 predictions (written before any run; scored after the fit rules are frozen)
P1 every run PASSes (stop-on-fail).
P2 z_k30 vertex and fragment programs = cap7 k30 word for word.
P3 S sources: the slot field holds the shared register number (k08/k30 G1); R sources the attribute register number.
P4 table constants keep the fragment indices (2.0 0, 1.0 1, 0.5 2, 0.25 6, 0.125 9, 0.75 13); 3.0 = 3 (k04).
P5 h_q16 and h_q32 have the same USC vertex program; the half conversion is in the fetch (PDS) words.
P6 f_cy = k25 with the uniform DMA moved, USC identical (as k27 = k24).
"""


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    nfit = sum(not v['blind'] for v in RUNS.values()); nbl = len(RUNS) - nfit
    if '--list' in a:
        for n, v in sorted(RUNS.items()): print('%-10s %s %-5s exp=%08x tol=%d  %s' % (n, v['fam'], 'BLIND' if v['blind'] else '', v['exp'], v['tol'], v['q']))
        print(len(RUNS), 'runs:', nfit, 'fit,', nbl, 'blind'); return 0
    assert len(RUNS) <= MAXRUNS and nbl >= BLINDMIN, (len(RUNS), nbl)
    cap = os.path.abspath(a[0])
    src = a[a.index('--push-from') + 1] if '--push-from' in a else None
    import paths
    glslc = paths.glslc(); bad = 0
    for sub, blind in (('', False), ('blind', True)):
        c = os.path.join(cap, sub); push = os.path.join(c, 'push'); os.makedirs(os.path.join(push, 'c8'), exist_ok=True)
        shutil.copy2(os.path.join(src or os.path.join(cap, '..', 'c8w', 'b'), 'captri'), os.path.join(push, 'captri'))
        for x in ('vadump_gfx.so', 'fulllog_gfx.so'):
            shutil.copy2(os.path.join(src or os.path.join(cap, '..', 'cap6', 'push'), x), os.path.join(push, x))
        R2 = {n: v for n, v in sorted(RUNS.items()) if v['blind'] == blind}
        jobs = ['# cap8 (sh/gencap8.py) %s runs; predictions in %s' % ('BLIND' if blind else 'fit', os.path.join(cap, 'pred.txt'))]
        for n, v in R2.items():
            d = os.path.join(push, 'c8', n)
            if os.path.isdir(d): shutil.rmtree(d)
            os.makedirs(d)
            open(os.path.join(d, 'tri_vb.vert'), 'w').write(v['vert']); open(os.path.join(d, 'tri.frag'), 'w').write(v['frag'])
            for f, st in (('tri_vb.vert', 'vert'), ('tri.frag', 'frag')):
                r = subprocess.run([glslc, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, f), '-o',
                                    os.path.join(d, f + '.spv')], capture_output=True, text=True)
                if r.returncode: bad += 1; print('COMPILE FAIL', n, f, r.stderr.strip())
            jobs.append('%s %s %s colour=0x%08x expect=0x%08x tol=%d dir=c8/%s' % (n, v.get('mode', 'va'), v['args'], COLOUR, v['exp'], v['tol'], n))
        open(os.path.join(c, 'jobs.txt'), 'w').write('\n'.join(jobs) + '\n')
        json.dump(R2, open(os.path.join(c, 'spec.json'), 'w'), indent=1)
    pred = [PRED] + ['%s %s %s exp=%08x tol=%d | %s' % (n, v['fam'], 'BLIND' if v['blind'] else 'fit  ', v['exp'], v['tol'], v['q'])
                     for n, v in sorted(RUNS.items())]
    open(os.path.join(cap, 'pred.txt'), 'w').write('\n'.join(pred) + '\n')
    print('%d runs (%d fit, %d blind) written to %s, %d compile failures' % (len(RUNS), nfit, nbl, cap, bad))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
