#!/usr/bin/env python3
"""Capture package capblur3: what keeps a rounding to half in the vendor's compiler? capblur2's shaders of iOS's variable_blur_downsample, with the mark NoContraction put where iOS's module has it: on the
conversions to and from half, not on the sums. GLSL cannot say that; the marks are moved in the SPIR-V behind glslc (spvmark.py). Compile only.
usage: gencapblur3.py OUTDIR             writes the package (as gencapblur2.py; BLUR2_TESTS: the output of `gencapblur2.py tests2`)
       gencapblur3.py read OUTDIR [-v]   the bar of pred.txt
Names: m_TEXEL_E_MARK[_x]   TEXEL: r each texel rounded to half first, as iOS's module writes it, n not   E, the end: 3 as the module writes it, 1 as the live program has it (gencapblur2)
  MARK: c every conversion, h those to half alone, a every conversion and every sum and product, 0 none     _x: each texel through the choice by the XR flag"""
import hashlib, inspect, json, os, subprocess, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import gencapblur as g1, gencapblur2 as g2
from spvmark import mark
P = os.environ['PVRSP']; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()
READER = [os.path.join(HERE, f) for f in ('gencapblur2.py', 'gencapblur3.py', '../tools/learn/symrun.py', '../tools/learn/matrun.py', '../tools/learn/fdec.py')]


def shaders():
    L = [dict(next(x for x in json.load(open(P + '/capblur/spec.json')) if x['name'] == 'vd_f32'), why='the first control')]
    for t in 'rn':
        for end in (3, 1):
            for xr in (False, True):
                for m in ('cha0' if t == 'r' else 'cha') if end == 3 else 'ch':
                    g2.OUT.clear(); g2.form('v', end, xr); x = g2.OUT[0]; x['name'] = 'm_%s_%d_%s%s' % (t, end, m, '_x' if xr else ''); x['mark'] = m; x['why'] = 'where the marks stand'
                    if t == 'r':
                        for i in range(1, 14): a = '  vec4 T%d = ' % i; k = x['frag'].index(a) + len(a); e = x['frag'].index(';\n', k); x['frag'] = x['frag'][:k] + 'vec4(f16vec4(%s))' % x['frag'][k:e] + x['frag'][e:]
                    L.append(x)
    return L + [dict(next(x for x in json.load(open(P + '/capblur2/spec.json')) if x['name'] == 'b_v_3'), why='the second control')]


PRED = """Frozen before the run.
CONTROLS: vd_f32 has, word for word, the program it has in capblur, and b_v_3 the one it has in capblur2. If not, nothing is said.
THE READER THAT DECIDES is gencapblur2's second one, which also reads the draw's XR flag as a compare with 0; no other. It and what it stands on, frozen here:
%(reader)s
Its four tests, before this run, on programs that were there already:
%(tests)s
  The one change that passes as the same, by hand: group 500 then writes its half into both halves of the place, and group 501 writes the lower one anew before anything reads it. It is the same.

WHAT IS ASKED: does the vendor keep a rounding to half when the conversion itself is marked NoContraction? In iOS's module 58 of 58 conversions are, in ours so far none, and ours lost their roundings.
How it is counted: the sums of two texels, and of such a sum and a texel, of the three rings: nine; how many of them stand under a rounding to half, in channel 0. The live program: nine of nine.

SHOWN, only if all three hold:
  1. EVERY form marked as iOS's module, m_*_c and m_*_c_x (8), has nine of nine;
  2. THE COUNTER-TEST: m_r_3_0 and m_r_3_0_x, the very modules of m_r_3_c and m_r_3_c_x with the marks taken off again, have fewer than nine;
  3. m_r_3_c_x, iOS's module as near as we can write it, is GOOD.
  1 and 2 without 3: the mark keeps the roundings of the rings, and something else is missing for the whole. 1 without 2: the marks are not the cause. Not 1: the lead was wrong.
MUST BE GOOD if the marks are the cause: m_r_3_c_x.   MUST NOT BE GOOD then: m_r_3_0, m_r_3_0_x.   Of all others nothing is said beforehand.
GOOD, for a form by itself, as in capblur2: the live program's expression in all four channels, each weight's place with the live number, steps of x for steps of x and of y for y, within 0.004 of iOS's
  formula in 200 cases. A program that is not read is not good.
A DOUBT, written down before: iOS's module marks the rounding of each texel as well, and the live program does not have that rounding. So the mark does not keep every one, or the vendor takes a texel for a
  half already. If m_r_*_c keep it, m_r_3_c_x is not good, and the live program's lack of it has another reason, told as open.
NOT SHOWN by a good form: the signs of the steps, the sampler, level and wait bits, a picture (as in capblur2).
"""


def main(d):
    import alu_gen, gen
    real = gen.compile_all; L = shaders(); marks = {x['name']: x.pop('mark') for x in L if 'mark' in x}; val = alu_gen.tool('spirv-val'); note = []
    def compile_all(S, out, *a, **k):
        bad = list(real(S, out, *a, **k)); B = {}
        for n, m in sorted(marks.items()):
            p = '%s/tex/%s/tri.frag.spv' % (out, n); B[n], c = mark(open(p, 'rb').read(), m); open(p, 'wb').write(B[n]); r = subprocess.run([val, '--target-env', 'vulkan1.1', p], capture_output=True, text=True)
            if r.returncode: bad.append((n, 'spirv-val: ' + r.stderr))
            note.append('MODULE %s %s, %d marks' % (n, hashlib.sha256(B[n]).hexdigest(), c))
        for x in ('', '_x'): assert mark(B['m_r_3_c' + x], '0')[0] == B['m_r_3_0' + x]                # the counter-test is that module without its marks, and nothing else
        return bad
    gen.compile_all = compile_all; t = open(os.environ['BLUR2_TESTS']).read()
    if 'ALL FOUR PASSED' not in t or 'the second reader' not in t: raise SystemExit('BLUR2_TESTS: a file with the output of `gencapblur2.py tests2`, all four passed')
    g1.shaders = lambda: L; g1.PRED = PRED % {'tests': '\n'.join('  ' + l for l in t.strip().split('\n')), 'reader': '\n'.join('  %s  %s' % (sha(p), os.path.basename(p)) for p in READER)}
    g1.README = g2.README.replace('gencapblur2.py', 'gencapblur3.py').replace('once more: capblur had the right rings and the wrong last steps.', "and what keeps a rounding in\nit: the marks of our own SPIR-V are moved behind glslc, so push/tex holds other modules than src makes (their sums stand in pred.txt).")
    r = g1.main(d)
    if r: return r
    p = os.path.abspath(d) + '/pred.txt'; open(p, 'a').write('\n'.join(note) + '\n'); open(os.path.abspath(d) + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(p)); return 0


def kept(e):
    """how many sums of texels, or of such a sum and a texel, stand under a rounding to half: (rounded, all), and the texels rounded by themselves"""
    seen = {}; alone = set()
    def flat(x):
        """the texels of a sum of texels, or None"""
        if x[0] == 'tex': return {x}
        if x[0] in ('f', 'h') and x[1][0] == '+' and not any(n for _, n in x[1][1]):
            l = [flat(v) for v, _ in x[1][1]]; return None if None in l else set().union(*l)
        return {x[1]} if x[0] == 'h' and x[1][0] == 'tex' else None
    def go(x):
        if x[0] == 'h' and x[1][0] == 'tex': alone.add(x[1])
        t = flat(x)
        if t and len(t) > 1: seen[frozenset(t)] = seen.get(frozenset(t), False) or x[0] == 'h'
        for y in x:
            if isinstance(y, tuple): go(y)
    go(e); return sum(seen.values()), len(seen), len(alone)


def read(d, verbose):
    import symrun as s
    t = open(d + '/pred.txt').read()
    if open(d + '/pred.sha256').read().split()[0] != sha(d + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    if any(sha(p) not in t for p in READER): raise SystemExit('the reader is not the frozen one: %s' % [os.path.basename(p) for p in READER if sha(p) not in t])
    out = d + '/out/%s.va.ta3d'; same = [g2.dump(out % n) == g2.dump('%s/%s/out/%s.va.ta3d' % (P, q, n)) for n, q in (('vd_f32', 'capblur'), ('b_v_3', 'capblur2'))]; print('CONTROLS word for word: %s' % same)
    if not all(same): print('NOTHING IS SAID'); return 1
    g2.SECOND = True; K = {}; print('the live program: %d of %d sums rounded, %d texels rounded alone' % kept(g2.tail(g2.live(), s)[0])); names = [x['name'] for x in json.load(open(d + '/spec.json')) if x['name'].startswith('m_')]
    for n in names:
        try: K[n] = kept(g2.tail(g2.dump(out % n), s)[0]); print('%-10s %d of %d sums rounded, %d texels rounded alone' % (n, *K[n]))
        except (s.No, ValueError) as q: print('%-10s not read: %s' % (n, str(q)[:160]))
    c = [n for n in names if n.split('_')[3] == 'c']; nine = lambda n: K.get(n, (0, 0))[:2] == (9, 9); one = len(c) == 8 and all(map(nine, c)); two = all(n in K and K[n][0] < 9 for n in ('m_r_3_0', 'm_r_3_0_x'))
    print('1. every form marked as iOS\'s keeps nine of nine: %s\n2. the counter-test loses some again: %s\n3. is m_r_3_c_x good?' % (one, two)); return g2.read(d, verbose)


if __name__ == '__main__':
    A = sys.argv[1:]
    if len(A) > 1 and A[0] == 'read': sys.exit(read(os.path.abspath(A[1]), '-v' in A))
    if len(A) != 1 or A[0] == 'read': raise SystemExit(__doc__)
    sys.exit(main(A[0]))
