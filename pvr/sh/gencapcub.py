#!/usr/bin/env python3
"""Capture package cappath2: the three operand combinations of our own path_cubic (compiler/src/pathfrag.rs) that no capture of ours shows. Compile only, nothing is submitted.
usage: gencapcub.py OUTDIR            writes the package (needs GLSLC, NDK; as learn.py)
       gencapcub.py read OUTDIR [-v]  scores the frozen predictions on OUTDIR/out; -v: every program's groups
 d_IJ     a clamped difference of inputs I and J:                      add, A a register, C a register taken negative, clamped
 m_IJK    a clamped I * J - K:                                         fma, three registers, C negative, clamped
 n_IJK    a clamped K - I * J:                                         fma, three registers, A negative, clamped
 *_2      the clamped value is needed twice, so that it goes to a register of its own
 w_*      whole cubics of our own: open"""
import hashlib, json, os, random, shutil, struct, sys
from fractions import Fraction
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
sys.path.append(HERE)
import gencappath as path                                       # its targets and its vertex program; its own package is not touched
N = 6                                                           # inputs: a.x .. a.w, b.x, b.y
NAMES = ['a.x', 'a.y', 'a.z', 'a.w', 'b.x', 'b.y']
FORMS = {'d': ('add', (('A', 'R', False), ('C', 'R', True))), 'm': ('fma', (('A', 'R', False), ('B', 'R', False), ('C', 'R', True))), 'n': ('fma', (('A', 'R', True), ('B', 'R', False), ('C', 'R', False)))}
PAIRS = [(0, 1), (1, 0), (0, 5), (5, 0), (2, 3), (3, 2), (4, 1), (1, 4)]
TRIPLES = [(0, 1, 2), (2, 1, 0), (3, 4, 5), (5, 3, 4), (1, 5, 0), (4, 0, 3), (2, 5, 1), (3, 2, 4)]


def shaders():
    """t = the clamped value; then every other input once, step by step (precise: nothing is fused or moved), so that all six are iterated and the program is one function of numbers"""
    path.OUT.clear()
    for f, at in [('d', p) for p in PAIRS] + [(f, t) for f in 'mn' for t in TRIPLES]:
        i = [NAMES[k] for k in at]; rest = [NAMES[k] for k in range(N) if k not in at]
        e = {'d': '%s - %s', 'm': 'fma(%s, %s, -%s)', 'n': 'fma(-%s, %s, %s)'}[f] % tuple(i)
        for twice in (False, True):
            b = 'precise float t = clamp(%s, 0.0, 1.0);\n  precise float s = t * %s;\n' % (e, rest[0])
            for k, r in enumerate(rest[1:]): b += '  s = s %s %s;\n' % ('+*'[k % 2], r)
            if twice: b += '  s = s * t;\n'
            path.job('%s_%s%s' % (f, ''.join(map(str, at)), '_2' if twice else ''), [('a', 4), ('b', 2)], [2], b + '  c = s;', 1, why=e)
    cub = '''float y0 = max(gl_FragCoord.y, p0.y), y1 = min(gl_FragCoord.y + 1.0, p1y);
  float x0 = gl_FragCoord.x - p0.x, x1 = gl_FragCoord.x + 1.0 - p0.x, d = y0 - p0.y, e = y1 - p0.y;
  float h = clamp(y1 - y0, 0.0, 1.0);
  float a = clamp(dv.y * x1 - d, 0.0, 1.0), b = clamp(dv.y * x0 - d, 0.0, 1.0);
  float r0 = clamp(x1 - d * dv.x, 0.0, 1.0), r1 = clamp(x1 - e * dv.x, 0.0, 1.0);
  '''
    for n, e in (('all', '(h * a + b * r0 + r1 * h) * w + (a * r1 + b * h + r0 * a) * p1y'), ('sum', 'h * w + a * p1y + b * w + r0 * p1y + r1 * w + h * a * b * r0 * r1'), ('mix', 'min(r0, r1) * h * w + max(a, b) * abs(r0 - r1) * (y1 + y0 + x0 + x1 + d + e)')):
        path.job('w_' + n, [('p0', 2), ('dv', 2), ('p1y', 1), ('w', 1)], [2], cub + 'c = %s;' % e, 1, why='a cubic with more values alive')
    assert len({x['name'] for x in path.OUT}) == len(path.OUT)
    return list(path.OUT)


def r32(x):
    """an exact number rounded once to f32"""
    if x == 0: return 0.0
    s, a = (-1 if x < 0 else 1), abs(x); e = a.numerator.bit_length() - a.denominator.bit_length()
    if Fraction(2) ** e > a: e -= 1
    e = max(e, -126); q = a / Fraction(2) ** (e - 23); n = q.numerator // q.denominator; d = q - n
    if d > Fraction(1, 2) or d == Fraction(1, 2) and n & 1: n += 1
    return s * float(n * Fraction(2) ** (e - 23))


F = Fraction
clamp = lambda t: min(max(t, 0.0), 1.0)


def model(name, v):
    f, at = name.split('_')[:2]; at = [int(c) for c in at]; i = [F(v[k]) for k in at]; rest = [v[k] for k in range(N) if k not in at]
    t = clamp(r32({'d': lambda: i[0] - i[1], 'm': lambda: i[0] * i[1] - i[2], 'n': lambda: i[2] - i[0] * i[1]}[f]())); s = r32(F(t) * F(rest[0]))
    for k, r in enumerate(rest[1:]): s = r32(F(s) + F(r)) if k % 2 == 0 else r32(F(s) * F(r))
    return r32(F(s) * F(t)) if name.endswith('_2') else s


def isf(g):
    import norm
    return norm.cls(g) == 'float' and not (len(g) == 1 and g[0] & 15 == 10)


def run(G, R):
    """the float groups on numbers; fdec.Open where one is not read"""
    import fdec
    R, I, K = dict(R), {}, {0: 0.0, 1: 1.0}
    for g in G:
        if not isf(g): continue
        d = fdec.decode(g, (55, 56)); v, raw = {}, {}
        for q in 'ABC':
            if q not in d: continue
            o = d[q]; x = K[o[1][0]] if o[0] == 'K' else (R if o[0] == 'R' else I)[o[1]]; raw[q] = x
            if o[-1]: x = abs(x)
            v[q] = -x if o[-2] else x
        op = d['op']
        r = v['C'] if op == 'mov' else min(v['A'], v['C']) if op == 'min' else max(v['A'], v['C']) if op == 'max' else r32({'fma': lambda: F(v['A']) * F(v['B']) + F(v['C']), 'mul': lambda: F(v['A']) * F(v['B']), 'add': lambda: F(v['A']) + F(v['C'])}[op]())
        if d.get('sat'): r = clamp(r)
        if 'hand' in d: h = (d['place'], raw[d['hand']])
        (I if 'fwd' in d else R)[d['D'][0]] = r
        if 'hand' in d: I[h[0]] = h[1]
    return R[0]


def inputs(p):
    """register -> which of the six scalars, from the iteration words: a perspective one is stored below the register its issue names; places among the vertex outputs from offset 2 in steps of 2"""
    import learn
    w = learn.usc_state(p)[2:]; out = {}
    for i in range(0, len(w) - 1, 2):
        lo, hi = w[i], w[i + 1]
        if lo >> 16 & 1:
            for j in range((lo >> 18 & 3) + 1): out[(hi >> 22 & 0xff) - 1 + j] = ((lo & 0xff) - 2) // 2 + j
        if hi >> 31: break
    return out


def forms(G):
    """the float groups as (operation, ((slot, bank, sign), ..)) with their registers, clamped ones alone, no absolute value"""
    import fdec
    out = []
    for g in G:
        if not isf(g): continue
        try: d = fdec.decode(g, (55, 56))
        except fdec.Open: continue
        if d.get('sat') and not any(d[q][-1] for q in 'ABC' if q in d) and not any(d[q][0] != 'K' and d[q][2] != 'f32' for q in 'ABC' if q in d):
            out.append(((d['op'], tuple((q, d[q][0], d[q][-2]) for q in 'ABC' if q in d)), tuple(d[q][1] for q in 'ABC' if q in d)))
    return out


PRED = '''Frozen before the run.
FORM letter: among the shaders d_*, m_*, n_* the vendor uses the letter's combination in at least 3, with at least 3 different register triples (pairs for d):
  d  add, A a register, C a register taken negative, clamped
  m  fma, A, B and C registers, C taken negative, clamped
  n  fma, A, B and C registers, A taken negative, clamped
VALUE name: the program, decoded by fdec.py with no bit left over but 23, 41, 55, 56 and 64 to 69, and run on 400 random cases, gives what its GLSL says, bit for bit.
THE BAR, for each letter alone: its FORM line right, and every VALUE line right among the programs that have it. Then our path_cubic may use it. For path_cubic all three are needed.
A FORM line that is wrong says only that the vendor writes the same thing otherwise (for d perhaps with A negative). Then the compiler has to use the vendor's way, or it stays refused.
w_* are open: captured to be read, nothing is claimed.
'''
README = '''%(name)s (written by pvr/sh/gencapcub.py, NOT run). Own GLSL, %(n)d fragment programs with a small vertex program each, %(jobs)d jobs. cappath is another package and is not changed by this one.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in none of push/captri, captri_stop, captri_fstop (checked at
  build).
What for: path_cubic_frag_lph (6,182 binds of run1, 4.6 %%) as our compiler schedules it uses three operand combinations of which captures of ours show the fields, never all together.
Needs independentBlend and dynamic rendering (learn8 had both). Without one a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=N bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/%(name)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/%(name)s --phone /data/local/tmp/smelt%(name)s
Time: about %(sec)d s (0.7 s a shader, from learn3).
After the run:  grep -l "^TGT " out/*.out | wc -l  must print %(n)d; then  python3 pvr/sh/gencapcub.py read $PVRSP/%(name)s
'''


def main(d):
    import gen, learn
    d = os.path.abspath(d); name = os.path.basename(d); S = shaders()
    if name == 'cappath': raise SystemExit('cappath is frozen')
    if os.path.isdir(d + '/out') and os.listdir(d + '/out'): raise SystemExit(d + '/out exists: already run')
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/push/lists')
    bad = gen.compile_all(S, d + '/push'); shutil.move(d + '/push/src', d + '/src')
    if bad: print('COMPILE FAILURES:', *bad[:10], sep='\n  '); return 1
    learn.package(d, name, [], S); json.dump(S, open(d + '/spec.json', 'w'), indent=0)
    V = [x['name'] for x in S if x['fam'] in FORMS]
    open(d + '/pred.txt', 'w').write(PRED + ''.join('FORM %s\n' % f for f in FORMS) + ''.join('VALUE %s\n' % v for v in V))
    open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest())
    jobs = sum(1 for l in open(d + '/jobs.txt') if not l.startswith('#'))
    open(d + '/README.txt', 'w').write(README % dict(name=name, n=len(S), jobs=jobs, sec=round(0.7 * len(S) + 10)))
    print('%s: %d shaders in %d jobs, %d FORM and %d VALUE predictions' % (d, len(S), jobs, len(FORMS), len(V))); return 0


def value(G, regs, name, n=400):
    """cases in which program and GLSL agree; the clamped value inside 0..1, below and above all occur"""
    rnd = random.Random(name); ok = 0; f32 = lambda x: struct.unpack('<f', struct.pack('<f', x))[0]
    for _ in range(n):
        v = [f32(rnd.uniform(-1.5, 1.5)) for _ in range(N)]
        ok += struct.pack('<f', run(G, {r: v[p] for r, p in regs.items()})) == struct.pack('<f', model(name, v))
    return ok


def read(d, verbose):
    import fdec, learn
    if open(d + '/pred.sha256').read().split()[0] != hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest(): raise SystemExit('pred.txt is not the frozen one')
    V = [l.split()[1] for l in open(d + '/pred.txt') if l.startswith('VALUE ') and not l.startswith('VALUE name')]
    has, bad, none = {f: {} for f in FORMS}, [], 0
    for name in V:
        p = '%s/out/%s.va.ta3d' % (d, name)
        if not os.path.exists(p): none += 1; print('NO DUMP', name); continue
        G = [tuple(g) for g in learn.program(p)]; why = ''
        try:
            r = inputs(p)
            if sorted(r.values()) != list(range(N)): why = 'iterated: %s' % r
            else: k = value(G, r, name); why = '' if k == 400 else '%d of 400' % k
        except (fdec.Open, KeyError) as e: why = 'not read: %r' % e
        if why: bad.append(name); print('MISS VALUE', name, why)
        for f in FORMS:
            for k, regs in forms(G):
                if k == FORMS[f]: has[f].setdefault(name, set()).add(regs)
        if verbose: print(name, forms(G)); print('\n'.join('    ' + ' '.join('%08x' % w for w in g) for g in G))
    print('VALUE: %d right, %d wrong, %d without a dump' % (len(V) - len(bad) - none, len(bad), none)); good = True
    for f, h in has.items():
        t = set().union(*h.values()) if h else set(); ok = len(h) >= 3 and len(t) >= 3; miss = [n for n in h if n in bad]; good &= ok and not miss
        print('FORM %s: in %d shaders, %d sets of registers: %s; wrong values among them: %s -> %s' % (f, len(h), len(t), 'right' if ok else 'WRONG', miss or 'none', 'the bar' if ok and not miss else 'below the bar'))
    if verbose:
        for x in json.load(open(d + '/spec.json')):
            p = '%s/out/%s.va.ta3d' % (d, x['name'])
            if x['fam'] == 'w' and os.path.exists(p): print('OPEN', x['name'], forms([tuple(g) for g in learn.program(p)]))
    return not good


if __name__ == '__main__':
    if len(sys.argv) > 2 and sys.argv[1] == 'read': sys.exit(read(os.path.abspath(sys.argv[2]), '-v' in sys.argv))
    if len(sys.argv) != 2: raise SystemExit(__doc__)
    sys.exit(main(sys.argv[1]))
