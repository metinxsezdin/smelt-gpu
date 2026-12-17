#!/usr/bin/env python3
"""Batch cap13: operand banks without source reuse, affine and temp matrices, S >= 32, packed f16 fragment groups
(pvr/TARGET4-NOTES.md section 8). Same shell and captri3 as gencap8 (imported); fit runs in CAPDIR, blind in CAPDIR/blind.

usage: gencap13.py CAPDIR [--push-from DIR] [--list]
Families: I = isolated single operation (one ALU group in the program: v.x = op, v.yzw = distinct literals, so no
source can be reused and the result goes straight to an output); A = affine / temp matrices; H = shared registers 32+
(many distinct literals); G = packed f16 fragment groups (mul, add, mad, mov with constant, uniform, varying).
"""
import os, random, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import R, S, K, L, LP, f32, vrun, frun, RUNS, Fraction

RUNS.clear(); g8.MAXRUNS = 80
PAD = [L(x) for x in LP[1:4]]                      # v.yzw: three distinct literals (output moves from S)


def iso(name, e, q, blind=False):
    vrun(name, 'I', [e] + PAD, q, blind)


rng = random.Random(1301)
KIND = {'R': lambda: R(rng.choice(['z', 'w', 'q0', 'q1', 'q2', 'q3'])), 'S': lambda: S(rng.randrange(24)),
        'K': lambda: K(rng.choice([2.0, 0.5, 0.25, 0.125, 0.75])), 'L': lambda: L(rng.choice(LP[4:]))}


def pick(op, kinds):
    for _ in range(5000):
        ops = [KIND[k]() for k in kinds]
        if len({g8.gl(o) for o in ops}) < len(ops): continue
        if sum(o[0] in 'KL' for o in ops[:2]) == 2 and op != 'add': continue
        if op in ('add', 'sub') and all(o[0] in 'KL' for o in ops): continue
        e = (op,) + tuple(ops)
        if Fraction(1, 64) <= g8.ev(e) <= Fraction(63, 64): return e
    raise SystemExit('no %s %s' % (op, kinds))


FIT = [('mul', k) for k in ('RR', 'RS', 'SR', 'RK', 'SK', 'SS', 'RL', 'SL')] + \
      [('add', k) for k in ('RR', 'RS', 'SR', 'RK', 'SK', 'SS', 'SL', 'KS')] + \
      [('fma', k) for k in ('RRR', 'RSS', 'SRS', 'RSR', 'SSR', 'RKS', 'SKR', 'RRS', 'SSS', 'RLS', 'SRK', 'RRK')] + \
      [('sub', k) for k in ('RR', 'RS', 'LR', 'RK')] + [('nfma', k) for k in ('RSS', 'SRR')]
for i, (op, k) in enumerate(FIT):
    iso('i%02d_%s_%s' % (i, op, k), pick(op, k), 'isolated %s %s' % (op, k))
# register steps: the same op with one operand moved (R4..R7, S low/high)
for i, (a, b) in enumerate([('q0', 0), ('q1', 7), ('q2', 15), ('q3', 23), ('z', 9), ('w', 18)]):
    iso('i%02d_step' % (40 + i), ('fma', R(a), S(b), S((b + 5) % 24)), 'isolated fma R%s S%d S%d' % (a, b, (b + 5) % 24))
# ---- A: affine and temp matrices
QS = [R('q%d' % c) for c in range(4)]
def mrow(r, first): return ('fma', S(12 + r), QS[3], ('fma', S(8 + r), QS[2], ('fma', S(4 + r), QS[1], first)))
vrun('a_aff', 'A', [mrow(r, ('fma', S(r), QS[0], S(20 + r))) for r in range(4)], 'u.m * q + u.b')
g8.RUNS['a_aff']['vert'] = g8.RUNS['a_aff']['vert'].replace('v = ' + g8.RUNS['a_aff']['vert'].split('v = ')[1].split(';')[0], 'v = u.m * q + u.b')
LA = [Fraction(k, 256) for k in (3, 5, 7, 9)]
vrun('a_affl', 'A', [mrow(r, ('fma', S(r), QS[0], L(LA[r]))) for r in range(4)], 'u.m * q + literal vec4')
g8.RUNS['a_affl']['vert'] = g8.RUNS['a_affl']['vert'].replace('v = ' + g8.RUNS['a_affl']['vert'].split('v = ')[1].split(';')[0],
    'v = u.m * q + vec4(%s)' % ', '.join(g8.lit(float(x)) for x in LA))
vrun('a_tmp', 'A', [L(LP[r]) for r in range(4)], 'u.m * (q * u.a): matrix applied to a temp (labels: see vert)')
g8.RUNS['a_tmp']['vert'] = g8.RUNS['a_tmp']['vert'].replace('v = ' + g8.RUNS['a_tmp']['vert'].split('v = ')[1].split(';')[0], 'v = u.m * (q * u.a)')
g8.RUNS['a_tmp']['comps'] = []
# expected value of u.m * (q * u.a): exact per-op rounding as the compiler would do it (mul then fma chain)
def mt(r):
    t = [Fraction(f32(g8.Q2[c] * g8.UV[16 + c])) for c in range(4)]; x = Fraction(f32(g8.UV[r] * t[0]))
    for c in range(1, 4): x = Fraction(f32(g8.UV[4 * c + r] * t[c] + x))
    return x
g8.RUNS['a_tmp']['exp'] = g8.word([g8.unorm8(mt(r)) for r in range(4)]); g8.RUNS['a_tmp']['vals'] = [float(mt(r)) for r in range(4)]
# ---- H: shared registers 32 and up: 40 distinct literals, the last ones read by an isolated-looking fma
LH = [Fraction(k, 1024) for k in range(3, 160, 4)]                     # 40 values, none in the table / UV / Q2
def hsum(ks):
    e = ('mul', L(ks[0]), QS[0])
    for i, k in enumerate(ks[1:]): e = ('fma', L(k), QS[(i + 1) % 4], e)
    return e
vrun('h_s32', 'H', [hsum(LH[10 * c:10 * c + 10]) for c in range(4)], '40 literals: shared registers up to ~S45')
vrun('h_s32b', 'H', [hsum(LH[10 * c + 5:10 * c + 15] if c < 3 else LH[35:40] + LH[:5]) for c in range(4)], 'other order')
# ---- G: packed f16 fragment groups (vertex: v = small literal vector, noperspective mediump)
KV2 = [0.125, 0.25, 0.375, 0.5]
KS2 = 'vec4(0.125, 0.25, 0.375, 0.5)'
C = g8.C
def G(n, body, vals, q, blind=False):
    frun(n, body, vals, q, blind, vbody='v = %s;' % KS2)
    RUNS[n]['fam'] = 'G'
G('g_movc', 'o = p.c;', C, 'mov uniform (mediump)')
G('g_movk', 'o = vec4(0.375, 0.625, 0.875, 0.25);', [0.375, 0.625, 0.875, 0.25], 'mov constants')
G('g_mulc', 'o = v * p.c.x;', [f32(k * C[0]) for k in KV2], 'mul varying uniform')
G('g_mulk', 'o = v * 2.0;', [k * 2 for k in KV2], 'mul varying table constant')
G('g_mulv', 'o = v * v.wzyx;', [a * b for a, b in zip(KV2, KV2[::-1])], 'mul varying varying')
G('g_addc', 'o = v + p.c.x;', [f32(k + C[0]) for k in KV2], 'add varying uniform')
G('g_addk', 'o = v + 0.25;', [k + 0.25 for k in KV2], 'add varying table constant')
G('g_addv', 'o = v + v.yxwz;', [a + b for a, b in zip(KV2, (0.25, 0.125, 0.5, 0.375))], 'add varying varying')
G('g_madc', 'o = fma(v, p.c.xxxx, p.c.yyyy);', [f32(k * C[0] + C[1]) for k in KV2], 'mad varying uniform uniform')
G('g_madk', 'o = fma(v, vec4(2.0), vec4(0.25));', [k * 2 + 0.25 for k in KV2], 'mad varying constants')
G('g_madv', 'o = fma(v, v, p.c.xxxx);', [f32(k * k + C[0]) for k in KV2], 'mad varying varying uniform')
G('g_subc', 'o = p.c.y - v;', [f32(C[1] - k) for k in (0.125, 0.25, 0.375, 0.5)][:2] + [0.0, 0.0], 'sub uniform minus varying (clamps)')
# ---- BLIND
brng = random.Random(1399)
for i, (op, k) in enumerate([('mul', 'SR'), ('mul', 'KR'), ('add', 'SK'), ('add', 'RS'), ('fma', 'SSR'), ('fma', 'RSK'),
                             ('fma', 'SRS'), ('fma', 'RRS'), ('fma', 'KRS'), ('sub', 'RS'), ('mul', 'SS'), ('add', 'LS')]):
    rng = brng
    iso('xi%02d_%s_%s' % (i, op, k), pick(op, k), 'blind isolated %s %s' % (op, k), blind=True)
G('xg_mulc', 'o = v * p.c.z;', [f32(k * C[2]) for k in KV2], 'mul varying uniform c.z', blind=True)
G('xg_addk', 'o = v + 0.125;', [k + 0.125 for k in KV2], 'add varying table constant 0.125', blind=True)
G('xg_madc', 'o = fma(v, p.c.zzzz, p.c.xxxx);', [f32(k * C[2] + C[0]) for k in KV2], 'mad varying uniform uniform', blind=True)
vrun('xa_aff', 'A', [mrow(r, ('fma', S(r), QS[0], S(16 + r))) for r in range(4)], 'u.m * q + u.a', blind=True)
RUNS['xa_aff']['vert'] = RUNS['xa_aff']['vert'].replace('v = ' + RUNS['xa_aff']['vert'].split('v = ')[1].split(';')[0], 'v = u.m * q + u.a')

g8.PRED = """cap13 predictions (written before any run)
P1 isolated groups: bit 23 set (result to a temp read by the output), bits 8/18 clear, no word-2 bit 73/76, no reads with 34-36.
P2 the operand banks of an isolated group are a function of (op, kind of A, kind of B, kind of C) plus F1 fields.
P3 a_aff / xa_aff: rows = M1 groups c = 1..3; first group = fma(S m, R4, S b) in the h_ar32 form.
P4 h_s32: S registers 32+ use one more bit per field (A, B; unknown which).
P5 g_mulc = k25 form with the vertex literal changed only.
"""

if __name__ == '__main__':
    sys.argv[0] = 'gencap13'
    sys.exit(g8.main())
