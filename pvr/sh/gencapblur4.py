#!/usr/bin/env python3
"""Capture package capblur4: iOS's variable_blur_downsample (8b2161) once more. capblur2's b_k_1 has every ring of the live program; asked for here: its last step in one group, and the texels' places made in
one step, K * size + uv, as the live program makes them. Compile only.
usage: gencapblur4.py OUTDIR | tests | read OUTDIR [-v]      (as gencapblur2.py; BLUR4_TESTS: the output of `tests`)
Names: e_PLACE_PAIR_END[_a]   PLACE: p uv + K * size, f fma(K, size, uv)   PAIR: v the last sums of D and B rounded four channels of a ring at a time, w one channel of both rings at a time (packHalf2x16)
  END, all in half arithmetic: s D w3 + B w2 + C, d dot((D, B), (w3, w2)) + C, k as b_k_1     _a: every sum, product and conversion marked NoContraction (spvmark.py)"""
import hashlib, inspect, json, os, subprocess, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import gencapblur as g1, gencapblur2 as g2
from spvmark import mark
P = os.environ['PVRSP']; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); PLAIN = g2.tail
READER = [os.path.join(HERE, f) for f in ('gencapblur2.py', 'gencapblur4.py', '../tools/learn/symrun.py', '../tools/learn/matrun.py', '../tools/learn/fdec.py')]


def form(place, pair, end, marks):
    g2.OUT.clear(); g2.form('k', 1, False); x = g2.OUT[0]; f = x['frag']; w = lambda k: 'float16_t(%s)' % g2.W_[k]
    if place == 'f':
        for a, b in g1.TAPS:
            t = 'uv + vec2(%s * u.sx, %s * u.sy)' % (a, b); assert f.count(t) == 1
            f = f.replace(t, 'vec2(%s, %s)' % tuple('uv.' + c if k.strip('-') == '0.0' else 'fma(%s, u.s%s, uv.%s)' % (k, c, c) for k, c in ((a, 'x'), (b, 'y'))))
    if end != 'k':
        last = {k: '  %s = pk(vec4(%s) + T%d);\n' % (k, k, g2.RING[k][3]) for k in 'BD'}; i = f.index('  vec4 O = '); f = f[:i] + '  o = vec4(O);\n}\n'
        if pair == 'w':
            for l in last.values(): assert f.count(l) == 1; f = f.replace(l, '')
        b = '  vec4 O;\n'
        for c in 'xyzw':
            q = 'unpackHalf2x16(packHalf2x16(vec2(D.%s + T%d.%s, B.%s + T%d.%s)))' % (c, g2.RING['D'][3], c, c, g2.RING['B'][3], c) if pair == 'w' else 'vec2(D.%s, B.%s)' % (c, c)
            b += '  f16vec2 q%s = f16vec2(%s);\n  O.%s = float(%s + float16_t(C.%s));\n' % (c, q, c, 'q%s.x * %s + q%s.y * %s' % (c, w('D'), c, w('B')) if end == 's' else 'dot(q%s, f16vec2(%s, %s))' % (c, g2.W_['D'], g2.W_['B']), c)
        f = f[:i] + b + '  o = O;\n}\n'
    x.update(frag=f, name='e_%s_%s_%s%s' % (place, pair, end, '_a' if marks else ''), mark='a' if marks else '', why='the last step, and the places'); return x


def shaders():
    L = [dict(next(x for x in json.load(open(P + '/capblur2/spec.json')) if x['name'] == 'b_k_1'), why='the control')]
    return L + [form(a, b, c, m) for m in (False, True) for a in 'pf' for b, c in (('v', 's'), ('v', 'd'), ('w', 's'), ('w', 'd'))] + [form('f', 'v', 'k', m) for m in (False, True)]


def tail(words, s, picks=False):
    """gencapblur2's second reader with one thing more: a step written as the product of two constants of the draw, K and the size, goes by K's place. The size is what all steps of that axis share"""
    class Seen:
        def __getattr__(self, n): return getattr(s, n)
        def run(self, *a, **k):
            o, way = s.run(*a, **k); T = set()
            for x in o: g2.texels(x, T)
            both = lambda x: next((v[1] for v, n in x[1][1] if not n and v[0] == '*' and all(y[0] == 's' for y in v[1])), None) if x[0] == 'f' and x[1][0] == '+' else None; size = {}
            for axis in (2, 3): l = [set(both(t[axis])) for t in T if both(t[axis])]; size[axis] = set.intersection(*l) if l else set()
            if any(len(v) > 1 for v in size.values()) or any(both(t[a]) and not size[a] for t in T for a in (2, 3)): raise s.No('the steps of an axis share no one size')
            def place(x, axis):
                q = both(x); return x if not q else (x[0], ('+', tuple(((next(y for y in q if y not in size[axis]), n) if v[0] == '*' else (v, n)) for v, n in x[1][1])))
            def go(x): return ('tex', x[1], place(x[2], 2), place(x[3], 3)) if x[0] == 'tex' else tuple(go(y) if isinstance(y, tuple) else y for y in x)
            return [go(x) for x in o], way
    return PLAIN(words, Seen(), picks)


def one_step(words, s):
    """how many of the texels' coordinates that are not the pixel's own are made in one step from the size and the pixel's"""
    T = set()
    for x in s.run([q for q in s.parse(words) if q[0] != 'other'], {}, picks=False)[0]: g2.texels(x, T)
    c = {t[a] for t in T for a in (2, 3) if t[a][0] == 'f'}; return sum(any(v[0] == '*' for v, _ in x[1][1]) for x in c), len(c)


def tests():
    import symrun as s
    g2.SECOND = True; same = n = 0
    for f in ('b_v_1', 'b_v_3', 'b_p_1', 'b_p_3', 'b_k_1', 'b_k_2', 'b_k_3', 'b_a_1', 'b_a_3'): w = g2.dump('%s/capblur2/out/%s.va.ta3d' % (P, f)); n += 1; same += PLAIN(w, s) == tail(w, s)
    print('the reader with the new part says the same as without it of %d of %d programs of capblur2, and of the live one: %s' % (same, n, PLAIN(g2.live(), s) == tail(g2.live(), s))); g2.tail = tail; return g2.tests() or same != n


PRED = """Frozen before the run.
CONTROL: b_k_1 has, word for word, the program it has in capblur2. If not, nothing is said.
THE READER THAT DECIDES is gencapblur2's second one with one part more, written before this run (`tail` in gencapblur4.py: a step as a product of two constants). It and what it stands on:
%(reader)s
Its tests, before this run:
%(tests)s
  The one change that passes as the same, by hand: group 500 then writes its half into both halves of the place, and group 501 writes the lower one anew before anything reads it. It is the same.
WHAT IS ASKED: a program of our own that computes what the live 8b2161 computes for a texture that is not XR.
GOOD, for a form by itself: (a) the live program's expression in all four channels, each weight's place with the live number, steps of x for steps of x and of y for y, within 0.004 of iOS's formula;
  and (b) all its steps' places made in one step from the size and the pixel's place, as the live program's 8 different ones are. (a) without (b) is told as "right but for the places" and is not good.
EXPECTED: at least one of e_f_w_s, e_f_w_d is good. If (a) holds for some and (b) for others but no form has both, the good halves say what to build from named fields.
NOT SHOWN by a good form: which step's place takes which sign (the map of places says it), the sampler, level and wait bits (by hand, against the live program's), a picture.
"""


def main(d):
    import alu_gen, gen
    real = gen.compile_all; L = shaders(); marks = {x['name']: x.pop('mark') for x in L if 'mark' in x}; val = alu_gen.tool('spirv-val'); note = []
    def compile_all(S, out, *a, **k):
        bad = list(real(S, out, *a, **k))
        for n, m in sorted(marks.items()):
            p = '%s/tex/%s/tri.frag.spv' % (out, n)
            if m and os.path.exists(p):
                b, c = mark(open(p, 'rb').read(), m); open(p, 'wb').write(b); r = subprocess.run([val, '--target-env', 'vulkan1.1', p], capture_output=True, text=True); note.append('MODULE %s %s, %d marks' % (n, hashlib.sha256(b).hexdigest(), c))
                if r.returncode: bad.append((n, 'spirv-val: ' + r.stderr))
        return bad
    gen.compile_all = compile_all; t = open(os.environ['BLUR4_TESTS']).read()
    if 'ALL FOUR PASSED' not in t or 'of 9 programs' not in t: raise SystemExit('BLUR4_TESTS: a file with the output of `tests`, all passed')
    g1.shaders = lambda: L; g1.PRED = PRED % {'tests': '\n'.join('  ' + l for l in t.strip().split('\n')), 'reader': '\n'.join('  %s  %s' % (sha(p), os.path.basename(p)) for p in READER)}
    g1.README = g2.README.replace('gencapblur2.py', 'gencapblur4.py').replace('once more: capblur had the right rings and the wrong last steps.', "once more: capblur2's b_k_1 had every\nring; here the last step and the texels' places. The _a forms' modules are marked behind glslc (their sums stand in pred.txt).")
    r = g1.main(d)
    if r: return r
    p = os.path.abspath(d) + '/pred.txt'; open(p, 'a').write('\n'.join(note) + '\n'); open(os.path.abspath(d) + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(p)); return 0


def read(d, verbose):
    import symrun as s
    t = open(d + '/pred.txt').read()
    if open(d + '/pred.sha256').read().split()[0] != sha(d + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    if any(sha(p) not in t for p in READER): raise SystemExit('the reader is not the frozen one')
    out = d + '/out/%s.va.ta3d'; ctl = g2.dump(out % 'b_k_1') == g2.dump(P + '/capblur2/out/b_k_1.va.ta3d'); print('CONTROL word for word: %s' % ctl)
    if not ctl: print('NOTHING IS SAID'); return 1
    g2.SECOND = True; g2.tail = tail; L = tail(g2.live(), s); want = g2.numbers(L, g2.LIVE_SIDE); good = []; print('the live program makes %d of %d places in one step' % one_step(g2.live(), s))
    for x in json.load(open(d + '/spec.json'))[1:]:
        p = out % x['name']
        try:
            w = g2.dump(p); e = tail(w, s); n = g2.values(p, e); off = g2.far(e, g2.a_side(e, n), n); M = g2.alike(L, e, s); a, b = one_step(w, s)
            if M is None: why = 'another expression, %.6f from the formula%s' % (off, ': ' + s.show(e[0], 5) if verbose else '')
            else:
                bad = [(k, v) for k, v in M[0].items() if (k[1] // 1000 != v[1] // 1000 or (k[1] % 1000 == 999) != (v[1] % 1000 == 999) if k[1] >= 2000 else n[v] != want[k])]
                why = 'places that do not fit: %s' % bad if bad else 'TEST 2 NOT PASSED' if off > .004 else '' if a == b else 'right but for the places'
            print('%-12s %4d words, %2d of %2d places in one step: %s' % (x['name'], len(w), a, b, why or 'GOOD: %.6f from the formula; steps %s' % (off, {'%s%+d' % ('xy'[k[1] // 1000 - 2], g2.LIVE_SIDE[k[1]]): 'S%d' % (v[1] % 1000) for k, v in sorted(M[0].items()) if k[1] in g2.LIVE_SIDE})))
            good += [] if why else [x['name']]
        except (s.No, s.Fork, ValueError, KeyError, StopIteration, IndexError) as q: print('%-12s not read: %s' % (x['name'], str(q)[:200]))
    print('GOOD FORMS: %s' % (', '.join(good) or 'none')); return 0


if __name__ == '__main__':
    A = sys.argv[1:]
    if A == ['tests']: sys.exit(tests())
    if len(A) > 1 and A[0] == 'read': sys.exit(read(os.path.abspath(A[1]), '-v' in A))
    if len(A) != 1 or A[0] == 'read': raise SystemExit(__doc__)
    sys.exit(main(A[0]))
