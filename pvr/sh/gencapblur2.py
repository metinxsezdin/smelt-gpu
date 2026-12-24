#!/usr/bin/env python3
"""Capture package capblur2: iOS's variable_blur_downsample (pipeline 8b2161, 4.19 % of run1's binds) in our own GLSL, written after what the live program computes. Compile only.
usage: gencapblur2.py OUTDIR             writes the package (needs GLSLC, NDK; as learn.py; the control is capblur's vd_f32)
       gencapblur2.py tests | tests2     the reader's four tests, on the live program and on capblur's vd_f32: it must pass them before the package runs
       gencapblur2.py read OUTDIR [-v]   the bar of pred.txt; read2, tests2: with the second reader (tail), which must be told apart from it in every report
What the live program computes, for a texture that is not XR (13 texels as f32, B the four corners, D the outer four, N the inner four, M the middle; every sum of a ring rounded to half):
  C = h(M w0 + h(N w1))     out = h(D w3 + B w2 + C)
Names: b_ST_E[_x]  ST, how a sum is rounded: v vec4(f16vec4(..)), p the same with `precise`, k packHalf2x16 and back, a kept as f16vec4
  E, the end: 1 as the live program has it, 2 in half arithmetic, 3 as iOS's module writes it (each step rounded)     _x: each texel through a choice by a flag, a component at a time, as in the module"""
import collections, hashlib, inspect, itertools, json, os, random, struct, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import gencapblur as g1
P = os.environ['PVRSP']; sys.setrecursionlimit(100000)
W_ = {'D': '0.056335449', 'B': '0.077087402', 'M': '0.10546875', 'N': '0.09020996'}; NUM = {k: float(v) for k, v in W_.items()}
RING = {'N': (6, 3, 8, 11), 'M': (7,), 'B': (4, 2, 10, 12), 'D': (5, 1, 9, 13)}
XR = 'vec4 xr(vec4 x) { return mix(x, clamp(x * 1023.0 - 384.0, vec4(-384.0), vec4(639.0)) * 0.001960784, bvec4(u.f != 0.0)); }\n'
PACK = 'vec4 pk(vec4 x) { return vec4(unpackHalf2x16(packHalf2x16(x.xy)), unpackHalf2x16(packHalf2x16(x.zw))); }\n'
OUT = []; SECOND = False


def form(st, end, xr):
    H = {'v': 'vec4(f16vec4(%s))', 'p': 'vec4(f16vec4(%s))', 'k': 'pk(%s)', 'a': 'f16vec4(%s)'}[st]; ty = {'v': 'vec4', 'p': 'precise vec4', 'k': 'vec4', 'a': 'f16vec4'}[st]
    h = lambda x: H % x; w = lambda k: 'float(float16_t(%s))' % W_[k]; a = lambda k: 'float16_t(%s)' % W_[k]
    fields = '  layout(offset = 0) float lod;\n  layout(offset = 4) float sx;\n  layout(offset = 8) float sy;\n  layout(offset = 12) float f;\n'; b = ''
    for i, p in enumerate(g1.TAPS): s = 'textureLod(t, uv + vec2(%s * u.sx, %s * u.sy), u.lod)' % p; b += '  vec4 T%d = %s;\n' % (i + 1, 'xr(%s)' % s if xr else s)
    for k in 'NBD':
        r = RING[k]; b += '  %s %s = %s;\n' % (ty, k, h('T%d + T%d' % r[:2]))
        for i in r[2:]: b += '  %s = %s;\n' % (k, h('vec4(%s) + T%d' % (k, i)))
    if end == 1: b += '  %s C = %s;\n  %s O = %s;\n' % (ty, h('T7 * %s + vec4(%s)' % (w('M'), h('vec4(N) * %s' % w('N')))), ty, h('vec4(D) * %s + vec4(B) * %s + vec4(C)' % (w('D'), w('B'))))
    elif end == 2: b += '  f16vec4 C = f16vec4(T7 * %s + vec4(f16vec4(N) * %s));\n  f16vec4 O = f16vec4(D) * %s + f16vec4(B) * %s + C;\n' % (w('M'), a('N'), a('D'), a('B'))
    else: b += '  %s C = %s;\n  C = %s;\n  C = %s;\n  %s O = %s;\n' % (ty, h('vec4(N) * %s' % w('N')), h('vec4(C) + vec4(%s)' % h('T7 * %s' % w('M'))), h('vec4(C) + vec4(%s)' % h('vec4(B) * %s' % w('B'))), ty, h('vec4(C) + vec4(%s)' % h('vec4(D) * %s' % w('D'))))
    OUT.append(dict(name='b_%s_%d%s' % (st, end, '_x' if xr else ''), kind='f', fam='b', frag=g1.HEAD % (fields, '', (XR if xr else '') + (PACK if st == 'k' else ''), b + '  o = vec4(O);\n'), vert3=g1.VERT % '', args=g1.ARGS,
                    vars={}, attrs={}, held=False, pred=None, twin=None, why='the live expression, asked for in another way'))


def shaders():
    OUT.clear(); OUT.append(dict(next(x for x in json.load(open(P + '/capblur/spec.json')) if x['name'] == 'vd_f32'), why='the control'))
    for xr in (False, True):
        for st in 'vpka':
            for end in (1, 2, 3): form(st, end, xr)
    return list(OUT)


# ---- the reader ----
half = lambda x: struct.unpack('<e', struct.pack('<e', x))[0]
f32 = lambda x: struct.unpack('<f', struct.pack('<f', x))[0]
# iOS's thirteen places by their two steps: -2, -1, 0, 1, 2 for the larger and the smaller, with the sign
size = lambda a: (-1 if a[0] == '-' else 1) * {g1.A: 1, g1.B: 2, '0.0': 0}[a.strip('-')]
TAP = {(size(a), size(b)): i + 1 for i, (a, b) in enumerate(g1.TAPS)}
# The live program's shared registers with the steps, for x (2000 on) and y (3000 on)
LIVE_SIDE = {2048: -2, 2049: 2, 2050: -1, 2051: 1, 3048: -2, 3049: 2, 3050: -1, 3051: 1}


def live(): l = next(l for l in open(P + '/hybrid/vert/livefrag/matrix.tsv') if l.startswith('8b2161')); return [int(x, 16) for x in l.rstrip('\n').split('\t')[3].split()]


def dump(p):
    import frag_fields as FF
    B = FF.load_dump(p); at = FF.usc(FF.words(B, FF.PP_DOUTU, 2)[0]); w = next(w for w in (FF.words(B, at, k) for k in range(2048, 0, -8)) if w); return w[:w.index(0x8000031c) + 1]


def tail(words, s, picks=False):
    """the four channels as expressions of 13 texels, each named by its place: ('s', 2000 + n) and ('s', 3000 + n) are the steps added to the pixel's x and y (register n; 999: none).
    picks: the draw's XR flag"""
    Q = s.parse(words); n = sum(k == 'tex' for k, _, _ in Q); Q = [x for x in Q if x[0] != 'other']; pix = {}
    if n != 13: raise s.No('%d texels' % n)
    def step(x, axis):
        """+R16, +R17 +S1 or +S50*L2 +R16"""
        t = [y for y, neg in x[1][1] if not neg] if x[0] == 'f' and x[1][0] == '+' else [x]; r = [y for y in t if y[0] == 'in' and y[1] < 1000]; a = [y for y in t if y not in r]
        if len(r) != 1 or len(a) > 1: raise s.No('a place that is not the pixel and a step: %s' % s.show(x))
        if pix.setdefault(axis, r[0]) != r[0]: raise s.No('two pixels')
        c = [y for y in (a[0][1] if a and a[0][0] == '*' else a) if y[0] == 's']
        if a and len(c) != 1: raise s.No('a step without a number: %s' % s.show(x))
        return ('s', 1000 * axis + (c[0][1] if c else 999), 'f32')
    def name(x):
        if x[0] == 'tex': return ('tex', x[1], step(x[2], 2), step(x[3], 3))
        # the second reader, written after capblur2's captures were seen: the draw's flag as a compare of a constant with 0, which holds in a draw that is not XR
        if SECOND and x[0] == 'ite' and x[1][:2] == ('cmp', 'eq') and x[1][2][0] == 's' and x[1][3] == s.ZERO: return name(x[2])
        return tuple(name(y) if isinstance(y, tuple) else y for y in x)
    return [name(x) for x in s.run(Q, {}, picks=picks)[0]]


def texels(x, out):
    if x[0] == 'tex': out.add(x)
    else:
        for y in x:
            if isinstance(y, tuple): texels(y, out)
    return out


def number(x, T, S):
    k = x[0]
    if k == 'tex': return T[x]
    if k == 's': return S[x]
    if k == '*': return number(x[1][0], T, S) * number(x[1][1], T, S)
    if k == '+': return sum((-1 if n else 1) * number(v, T, S) for v, n in x[1])
    if k in ('f', 'h'): return (f32 if k == 'f' else half)(number(x[1], T, S))
    raise ValueError('a number of %s' % k)


def which(e, side): return {t: TAP[side.get(t[2][1], 0), side.get(t[3][1], 0)] for c in e for t in texels(c, set())}


def rings(e, side):
    """{constant: the ring it stands before}"""
    at = which(e, side); out = collections.defaultdict(set)
    def go(x):
        if x[0] == '*':
            for p, q in (x[1], x[1][::-1]):
                if p[0] == 's' and p[1] < 2000: out[p] |= {at[t] for t in texels(q, set())}
        for y in x:
            if isinstance(y, tuple): go(y)
    for c in e: go(c)
    r = {p: [k for k, v in RING.items() if set(v) == T] for p, T in out.items()}
    if any(len(k) != 1 for k in r.values()): raise ValueError('a constant before no ring')
    return {p: k[0] for p, k in r.items()}


def module(T):
    """iOS's function, a rounding at every step, as its module writes it"""
    r = {}
    for k, v in RING.items():
        x = half(T[v[0]])
        for i in v[1:]: x = half(x + half(T[i]))
        r[k] = half(x * half(NUM[k]))
    return half(half(half(r['N'] + r['M']) + r['B']) + r['D'])


def far(e, side, S, n=200):
    """the largest distance from iOS's formula in n random cases, all four channels"""
    rnd = random.Random(20261224); worst = 0; at = which(e, side)
    for _ in range(n):
        T = {(i, c): f32(rnd.random()) for i in range(1, 14) for c in range(4)}; X = {t: T[i, t[1]] for t, i in at.items()}
        for c in range(4): worst = max(worst, abs(number(e[c], X, S) - module({i: T[i, c] for i in range(1, 14)})))
    return worst


def alike(a, b, s): return next(s.every(tuple(a), tuple(b), ({}, {})), None)
def numbers(e, side): return {p: (half if p[2] != 'f32' else f32)(NUM[k]) for p, k in rings(e, side).items()}
def constants(x, out):
    if x[0] == 's' and x[1] < 2000: out.add(x)
    if x[0] != 'tex':
        for y in x:
            if isinstance(y, tuple): constants(y, out)
    return out


def values(p, e):
    """the weights that lie in our own program's shared registers: the block is the place in the dump where each of them is one of the four. The steps do not lie there: they are products that a program
    of the driver's makes for each draw"""
    raw = open(p, 'rb').read(); W = sorted(set().union(*(constants(c, set()) for c in e))); at = lambda q, base: base + 4 * q[1] + (2 if q[2] == 'hi' else 0); hits = set(); found = []
    for v in NUM.values():
        for x in {struct.pack('<f', v), struct.pack('<f', half(v))} if W[0][2] == 'f32' else {struct.pack('<e', v)}:
            i = raw.find(x)
            while i >= 0: hits.add(i - at(W[0], 0)); i = raw.find(x, i + 1)
    for base in sorted(hits):
        try: n = {q: struct.unpack_from('<f' if q[2] == 'f32' else '<e', raw, at(q, base))[0] for q in W}
        except struct.error: continue
        if all(any(abs(x - v) < 1e-4 for v in NUM.values()) for x in n.values()) and len({round(x, 3) for x in n.values()}) == 4: found.append(n)
    if not found or any(x != found[0] for x in found): raise ValueError('the weights are found %d times' % len(found))
    return found[0]


def a_side(e, n):
    """sizes and signs for the steps of a program of ours that fit its weights: the ring a texel's weight names gives the size. WHICH SIGN a step has cannot be read here, so the first that fits is taken:
    the rings are the same turned over, and the distance from the formula says nothing of it"""
    T = sorted(set().union(*(texels(c, set()) for c in e))); steps = sorted({t[k][1] for t in T for k in (2, 3)} - {2999, 3999})
    for v in itertools.product((-2, -1, 1, 2), repeat=len(steps)):
        side = dict(zip(steps, v))
        if any(len({side[x] for x in steps if x // 1000 == a}) != sum(x // 1000 == a for x in steps) for a in (2, 3)) or any((side.get(t[2][1], 0), side.get(t[3][1], 0)) not in TAP for t in T): continue
        try: r = rings(e, side)
        except ValueError: continue
        if all(abs(NUM[r[p]] - x) < 1e-4 for p, x in n.items()): return side
    raise ValueError('no sizes fit the weights')


def tests():
    import fdec, symrun as s
    L = live(); e = tail(L, s); S = numbers(e, LIVE_SIDE); ok = []; own = P + '/capblur/out/vd_f32.va.ta3d'; f = tail(dump(own), s)
    d = far(e, LIVE_SIDE, S); ok.append(d <= .004); print("1. the live program is within %.6f of iOS's formula: 200 cases, four channels (0.004 allowed)" % d)
    n = values(own, f); d = far(f, a_side(f, n), n); ok.append(d <= .004); print('2. vd_f32, with the weights out of its dump, is within %.6f' % d)
    G = s.m.groups(L); e1 = tail(L, s, True); last = max(i for i, g in enumerate(G) if g[0] & 0x7f == 0x3e); C = collections.Counter(); left = []
    for i, g in enumerate(G):
        if i < last or not s.m.isf(g): continue
        was = s.m.dec(g)
        for q in 'ABCD':
            if q not in was or was[q][0] == 'K': continue
            for x in (*fdec.IDX[q], fdec.F32[q], fdec.HI[q]):
                h = list(g)
                if len(h) < 3: h[-1] &= 0x7fffffff; h += [0x400808, 0x400][len(h) - 1:]; h[-1] |= 1 << 31
                h[x // 32] ^= 1 << x % 32
                w = [w for j, y in enumerate(G) for w in (h if j == i else y)]; same = True
                try:
                    for flag, was_ in ((False, e), (True, e1)):              # the decoding of XR texels counts in draws with the flag alone, the raw texel in those without
                        if same: M = alike(was_, tail(w, s, flag), s); same = M is not None and all(k == v or k in S and S[k] == S.get(v) for k, v in M[0].items())
                except (s.No, ValueError, KeyError, IndexError, TypeError): C['no program any more'] += 1; continue
                C['the same' if same else 'told apart'] += 1
                if same: left.append((i, q, x, {k: v for k, v in was.items() if k in 'ABCD'}))
    k = C['the same'] + C['told apart']; ok.append(k >= 100 and C['told apart'] >= .95 * k); print('3. one bit changed behind the last texel, told apart with the flag 0 or with it 1:', dict(C)); [print('   the same:', x) for x in left[:40]]
    at = which(e[:1], LIVE_SIDE); a = next(t for t, i in at.items() if i in RING['D']); b = next(t for t, i in at.items() if i in RING['N']); swap = lambda x: {a: b, b: a}.get(x, x) if x[0] == 'tex' else tuple(swap(y) if isinstance(y, tuple) else y for y in x)
    M = alike(e[:1], [swap(e[0])], s); told = M is None or any(k != v for k, v in M[0].items()); ok.append(told); print('4. two texels of different weight exchanged: %s' % ('told apart' if told else 'NOT told apart'))
    print('ALL FOUR PASSED' if all(ok) else 'NOT PASSED: %s' % ok); return 0 if all(ok) else 1


def read(d, verbose):
    import symrun as s
    if open(d + '/pred.sha256').read().split()[0] != hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest(): raise SystemExit('pred.txt is not the frozen one')
    if not SECOND and tests(): return 1
    L = tail(live(), s); want = numbers(L, LIVE_SIDE); good = []; ctl = dump(d + '/out/vd_f32.va.ta3d') == dump(P + '/capblur/out/vd_f32.va.ta3d'); print('CONTROL word for word: %s' % ctl)
    for x in json.load(open(d + '/spec.json'))[1:]:
        p = '%s/out/%s.va.ta3d' % (d, x['name'])
        try:
            w = dump(p); e = tail(w, s); n = values(p, e); off = far(e, a_side(e, n), n); M = alike(L, e, s)
            if M is None: why = 'another expression, %.6f from the formula%s' % (off, ': ' + s.show(e[0], 12)[:300] if verbose else '')
            else:
                bad = [(k, v) for k, v in M[0].items() if (k[1] // 1000 != v[1] // 1000 or (k[1] % 1000 == 999) != (v[1] % 1000 == 999) if k[1] >= 2000 else n[v] != want[k])]; why = 'places that do not fit: %s' % bad if bad else ''
            if off > .004: why += ' TEST 2 NOT PASSED: nothing is said of it'
            print('%-9s %4d words: %s' % (x['name'], len(w), why or "GOOD: the live program's expression, %d places, %.6f from the formula; steps %s" % (len(M[0]), off, {'%s%+d' % ('xy'[k[1] // 1000 - 2], LIVE_SIDE[k[1]]): 'S%d' % (v[1] % 1000) for k, v in sorted(M[0].items()) if k[1] in LIVE_SIDE}))); good += [] if why else [x['name']]
        except (s.No, s.Fork, ValueError, KeyError, StopIteration, IndexError) as q: print('%-9s not read: %s' % (x['name'], str(q)[:200]))
    print('GOOD FORMS: %s' % (', '.join(good) or 'none') if ctl else 'NOTHING IS SAID: the control is another program'); return 0


PRED = """Frozen before the run.
CONTROL: vd_f32 has, word for word, the program it has in capblur. If not, nothing is said.
THE READER is written and has passed its four tests before the run, on programs that were there already (the live 8b2161 and capblur's vd_f32); `read` runs them again first:
%(tests)s
  The one change that passes as the same, by hand: group 500 then writes its half into both halves of the place, and group 501 writes the lower one anew before anything reads it. It is the same.
WHAT IS ASKED: which way of writing iOS's variable_blur_downsample becomes the live program's calculation, for a texture that is not XR (the flag of the draw 0, each choice by it taken as the texel itself)?
GOOD, for a form by itself: its four channels are the live program's as expressions, every rounding and the order of every sum included, by pvr/tools/learn/symrun.py; one place for one place through all four;
  each weight's place holds, in the dump, the number the live program has there; a step for x stands for a step for x, one for y for y. And test 2 holds for it: within 0.004 of iOS's formula in 200 cases.
NOT GOOD: any difference, a program that is not read, one whose texels come in halves (bit 35). Each is told by name, with its distance from the formula, which decides nothing.
WHAT A GOOD FORM DOES NOT SHOW: which sign and size a step's place holds (the driver's program for each draw makes them): the map of places says which place stands for which of iOS's steps, and whoever
  fills them must go by it. Nor that the texels' sampler, level and waits are right: their other bits are compared with the live program's by hand before anything is built on it. Nor a picture.
EXPECTED: no form without _x keeps the texels as f32 and the roundings (half); with _x at least one of b_k_1_x, b_v_1_x, b_p_1_x is good. If none is, the forms' own expressions say what the compiler moved.
"""
README = """%(name)s (written by pvr/sh/gencapblur2.py, NOT run). Own GLSL, %(n)d fragment programs with a small vertex program, %(jobs)d jobs.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in none of push/captri, captri_stop, captri_fstop (checked at build).
What for: iOS's variable_blur_downsample, 4.19 %% of run1's binds, once more: capblur had the right rings and the wrong last steps.
Needs what capblur had. Without it a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=N bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/%(name)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/%(name)s --phone /data/local/tmp/smelt%(name)s
Time: about %(sec)d s.
After the run:  grep -l "C0ONLY" out/*.out | wc -l  must print %(n)d
"""


def main(d):
    """the package, by capblur's own maker; it is not written unless the tests have passed: their output is a file, made by `tests`"""
    t = os.environ.get('BLUR2_TESTS'); t = open(t).read() if t else ''
    if 'ALL FOUR PASSED' not in t: raise SystemExit('BLUR2_TESTS: a file with the output of `tests`, all four passed')
    g1.shaders, g1.PRED, g1.README = shaders, PRED % {'tests': '\n'.join('  ' + l for l in t.strip().split('\n'))}, README; return g1.main(d)


if __name__ == '__main__':
    A = sys.argv[1:]
    if A == ['tests2']: SECOND = True; print('the second reader:'); sys.exit(tests())
    if A == ['tests']: sys.exit(tests())
    if len(A) > 1 and A[0] == 'read2': SECOND = True; A[0] = 'read'
    if len(A) > 1 and A[0] == 'read': sys.exit(read(os.path.abspath(A[1]), '-v' in A))
    if len(A) == 1 and A[0] != 'read': sys.exit(main(A[0]))
    raise SystemExit(__doc__)
