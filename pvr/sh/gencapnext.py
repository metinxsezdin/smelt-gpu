#!/usr/bin/env python3
"""Capture package capnext: iOS's luma_boost (4848f9) and edr_scale (e450fc), 1.38 % of run1's binds each, in our own GLSL, and what a discard changes in a pass. Compile only.
usage: gencapnext.py OUTDIR      writes the package (NEXT_TESTS: the output of `tests`)       gencapnext.py tests      the reader's tests       gencapnext.py read OUTDIR [-v]      the bar of pred.txt (by the reader of commit 500e2e2)       gencapnext.py read2 OUTDIR   what a second reader says
 l_*  luma_boost: k = h(c a); t = curve(h(b h(.2126 r + .7153 g + .0722 b)) .992 + .0039, .5); out = h(h(k t) + colour)
 e_*  edr_scale: x = h(a c / max(alpha, .0001)); y = h(b T1[x]); out = h(((noise - .5) amount + T2[y]) alpha), the amount 0 on black
 STYLES, how a rounding is asked for: k packHalf2x16 and back, v vec4(f16vec4(..)), a half arithmetic, m as v with every sum, product and conversion marked NoContraction (spvmark.py)
 d_no, d_yes  one small shader without and with a discard"""
import collections, hashlib, inspect, json, os, struct, subprocess, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import gencapcopy as cc
from spvmark import mark
P = os.environ['PVRSP']; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); sys.setrecursionlimit(100000)
READER = [os.path.join(HERE, f) for f in ('gencapnext.py', '../tools/learn/symrun.py', '../tools/learn/matrun.py', '../tools/learn/fdec.py')]
HEAD = '''#version 450
#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require
#extension GL_EXT_shader_16bit_storage : require
layout(set = 0, binding = 0) uniform sampler2D t;
layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput c0;
layout(std140, set = 0, binding = 3) uniform U { float16_t a; float16_t b; float16_t c; float16_t d; } u;
layout(std140, set = 0, binding = 4) uniform V { float16_t a; } v;
%slayout(location = 0) noperspective in vec2 uv;
layout(location = 1) noperspective in vec4 col;
layout(location = 0) out vec4 o;
float p1(float x) { return unpackHalf2x16(packHalf2x16(vec2(x, 0.0))).x; }
vec3 p3(vec3 x) { return vec3(unpackHalf2x16(packHalf2x16(x.xy)), p1(x.z)); }
%svoid main() {
%s}
'''
TABLE = 'layout(std430, set = 0, binding = 7) readonly buffer T { float16_t first[32768]; float16_t second[32768]; } g;\n'
LOOK = '''uint at(float x) { return (packHalf2x16(vec2(x, 0.0)) & 0xffffu) >> 1; }
vec3 one(vec3 c) { return vec3(float(g.first[at(c.r)]), float(g.first[at(c.g)]), float(g.first[at(c.b)])); }
vec3 two(vec3 c) { return vec3(float(g.second[at(c.r)]), float(g.second[at(c.g)]), float(g.second[at(c.b)])); }
'''


def shaders():
    L = []
    for st in 'kvam':
        q = 'v' if st == 'm' else st; one = {'k': 'p1(%s)', 'v': 'float(float16_t(%s))', 'a': 'float16_t(%s)'}[q]; three = {'k': 'p3(%s)', 'v': 'vec3(f16vec3(%s))', 'a': 'f16vec3(%s)'}[q]; f, v = ('float16_t', 'f16vec3') if q == 'a' else ('float', 'vec3'); h, H = (lambda x: one % x), (lambda x: three % x); U = (lambda x: 'u.' + x) if q == 'a' else (lambda x: 'float(u.%s)' % x)
        luma = '  vec4 d = subpassLoad(c0);\n  %s y = %s;\n  %s s = %s;\n  float e = texture(t, vec2(float(s) * 0.9921875 + 0.00390625, 0.5)).r;\n' % (f, h('0.0722046 * d.b + (0.2126465 * d.r + 0.7153320 * d.g)'), f, h('%s * y' % U('b')))
        luma += '  %s k = %s;\n  %s w = %s;\n  o = vec4(vec3(%s), d.a);\n' % (f, h('%s * %s' % (U('c'), U('a'))), f, h('float(k) * e'), H('vec3(float(w)) + d.rgb'))
        edr = '  vec4 d = subpassLoad(c0);\n  bool black = d.r == 0.0 && d.g == 0.0 && d.b == 0.0;\n  vec3 x = vec3(%s);\n  vec3 y = vec3(%s);\n' % (H('float(u.a) * d.rgb / max(d.a, 0.0001000166)'), H('float(u.b) * one(x)'))
        edr += '  float m = black ? 0.0 : float(v.a);\n  vec3 n = texture(t, gl_FragCoord.xy * 0.03125).rgb;\n  o = vec4(vec3(%s), d.a);\n' % H('((n - 0.5) * m + two(y)) * d.a')
        L += [dict(name='l_' + st, masks='f00', frag=HEAD % ('', '', luma), mark=st == 'm', why='luma_boost'), dict(name='e_' + st, masks='f00 table=1', frag=HEAD % (TABLE, LOOK, edr), mark=st == 'm', why='edr_scale')]
    for n, x in (('d_no', ''), ('d_yes', '  if (d.a < float(u.b)) discard;\n')): L.append(dict(name=n, masks='f00', frag=HEAD % ('', '', '  vec4 d = subpassLoad(c0);\n' + x + '  o = d * float(u.a);\n'), mark=False, why='what a discard changes'))
    for x in L: x['vert3'] = cc.VERT
    return L


# ---- the reader ----
def live(k):
    import pickle
    return list(next(iter(pickle.load(open(P + '/learn4work/uipl3.pkl', 'rb'))[k])))


def dump(p):
    import frag_fields as FF
    B = FF.load_dump(p); at = FF.usc(FF.words(B, 0xda0001d780, 2)[0]); w = next(w for w in (FF.words(B, at, k) for k in range(1024, 0, -8)) if w); return list(w[:w.index(0x8000031c) + 1])


def ends(words, s, flag=False, handed=False, groups=False, tile=None):
    """the halves that are written and that no calculation reads any more, as expressions, in the order they are written. A register or a value handed on that nothing readable wrote is a place of its own; a
    texel is a leaf by its place; whole-number groups are passed over: what they write is not known, so a value that should come from one shows as a place or as something older. A likeness that comes
    about by chance would need all of it to fit iOS's expression"""
    G = s.m.groups(words); Q = [('given', ('I0', 'f32'), 90), ('given', ('I1', 'f32'), 91)]
    for i, g in enumerate(G):
        if g == s.m.END: break
        # iOS's texel here; the groups of the same class that end in 040c0110 80000004 fetch the texture's description and are passed over
        if g[0] & 0x7f == 0x3e and g[2:] == (0x040d0110, 0x80040024): xy, to = s.field(g, s.TEX_XY), s.field(g, s.TEX_TO); Q.append(('tex', (xy, to, 0, None), i)); continue
        try: Q += [(k, d, i) for k, d, _ in s.parse(list(g) + list(s.m.END)) if k != 'other']
        except s.No: pass
    # What unpacks the picture behind the tile's mark is not read: a register that is read whole there, before anything readable writes it, and that held halves or nothing in front of the mark, has a colour.
    t = next((n for n, x in enumerate(Q) if x[0] == 'tile'), None)
    if t is not None:
        half = {}
        for k, d, _ in Q[:t]:
            if k == 'load': half.update({d[0] + z: d[1] < 2 for z in range(max(1, d[1] // 2))})
            elif k == 'f' and 'D' in d and 'fwd' not in d: half[d['D'][0]] = d['D'][1] != 'f32'
        seen, colours = set(), []
        for k, d, _ in Q[t + 1:]:
            if k != 'f': continue
            for q in 'ABC':
                if q in d and d[q][0] == 'R' and d[q][1] not in seen: seen.add(d[q][1]); colours += [d[q][1]] if d[q][2] == 'f32' and half.get(d[q][1], True) else []
            if 'D' in d and 'fwd' not in d: seen.add(d['D'][0])
        Q[t + 1:t + 1] = [('fill', (z, 600 + z), 92) for z in (colours if tile is None else tile)]
    F = [(n, d) for n, (k, d, i) in enumerate(Q) if k == 'f']; left = []
    for j, (n, d) in enumerate(F):
        if 'D' not in d or 'fwd' in d and not (handed and d['fwd'] == (5, 8, 18)) or d['D'][1] == 'f32': continue
        bank = 'I' if 'fwd' in d else 'R'
        for t in ('lo', 'hi') if d['D'][1] == 'x2' else (d['D'][1],):
            for _, e in F[j + 1:]:
                if any(q in e and e[q][:2] == (bank, d['D'][0]) and e[q][2] in (t, 'x2', 'f32') for q in 'ABC'): break
                if 'D' in e and ('I' if 'fwd' in e else 'R', e['D'][0]) == (bank, d['D'][0]) and e['D'][1] in (t, 'x2', 'f32'):
                    # a half handed on to nothing that is read here goes to a whole-number group: into a table
                    if bank == 'I': left.append((n, bank, d['D'][0], t))
                    break
            else: left.append((n, bank, d['D'][0], t))
    if groups: return {Q[n][2] for n, _, _, _ in left}
    return [s.run(Q[:n + 1], {}, False, [(b, r, t)], picks=flag)[0][0] for n, b, r, t in left]


def luma(words, s, flag=False):
    """the three channels of a program like luma_boost: of what is left at its end, those that have a texel in them"""
    has = lambda x: bool(x) and (x[0] == "tex" or any(isinstance(y, tuple) and has(y) for y in x)); return [x for x in ends(words, s, flag) if has(x)]


def alike(a, b, s):
    """iOS's three against ours in any order, with one map of places"""
    import itertools
    if len(a) != 3 or len(b) != 3: return None
    for q in itertools.permutations(b):
        M = next(s.every(tuple(a), tuple(q), ({}, {})), None)
        if M: return M[0]


def stages(words, s, flag=False):
    """the three stages of a program like edr_scale, of three channels each: what goes into the first tables, into the second, and what is left at the end. The tables lie between them, by whole-number
    groups that are not read: WHICH value looks up which place, and that a place is the half's bits over 2, is not seen here"""
    has = lambda x, k: bool(x) and (x[0] == k or any(isinstance(y, tuple) and has(y, k) for y in x)); E = [x for x in ends(words, s, flag, True) if x[0] == 'h' and x[1][0] == '*']
    a = [x for x in E if has(x, 'u')]; c = [x for x in E if has(x, 'tex')]; return a, [x for x in E if x not in a and x not in c], c


def told_apart(L, sets, s):
    """every group of a program one bit off: (counts, groups that count for nothing here, what passes as the same)"""
    import fdec
    G = s.m.groups(L); C = collections.Counter(); same = []; passed = []; errors = (s.No, s.Fork, ValueError, KeyError, IndexError, TypeError); A = {f: sets(L, s, f) for f in (False, True)}
    def told(G2):
        """None: not read; else whether it is told apart, with the texture's XR flag 0 or with it 1"""
        try: B = {f: sets([w for z in G2 for w in z], s, f) for f in A}
        except errors: return None
        return any((lambda N: N is None or any(p != v for p, v in N.items()))(alike(x, y, s)) for f in A for x, y in zip(A[f], B[f]))
    last = ends(L, s, handed=True, groups=True)
    for i, g in enumerate(G):
        if not s.m.isf(g): continue
        d = s.m.dec(g); mine = []
        for q in 'ABCD':
            if q not in d or d[q][0] == 'K': continue
            for b in (*fdec.IDX[q], fdec.F32[q], fdec.HI[q]):
                # where a finished result goes is not compared: into which register, or to which whole-number group
                if q == 'D' and i in last: C['where a finished result goes: not seen here'] += 1; continue
                h = list(g)
                if len(h) < 3: h[-1] &= 0x7fffffff; h += [0x400808, 0x400][len(h) - 1:]; h[-1] |= 1 << 31
                h[b // 32] ^= 1 << b % 32; mine.append((told(G[:i] + [tuple(h)] + G[i + 1:]), q, b, d))
        # a group none of whose operands is told apart works for something that is not compared: the texture's description, an address, alpha
        if not any(t for t, q, _, _ in mine if q != 'D'): passed.append((i, d['op'])); continue
        for t, q, b, _ in mine:
            C[{None: 'not read any more', True: 'told apart', False: 'the same'}[t]] += 1
            if t is False: same.append((i, q, b, {z: v for z, v in d.items() if z in 'ABCD'}))
    return C, passed, same


def tests():
    import fdec, symrun as s
    L = live('4848f9'); a = luma(L, s); print("1. iOS's luma_boost as read: %s" % ' | '.join(s.show(x, 30) for x in a)); I = lambda n, t='f32': ('in', n, t); S = lambda n: ('s', n, 'f32')
    y = ('h', ('+', ((('*', (S(3), I(2))), False), (('f', ('+', ((('*', (S(2), I(0))), False), (('f', ('*', (S(1), I(1)))), False)))), False)))); x = ('h', ('*', (I(3, 'lo'), y))); t = ('tex', 0, ('f', ('+', ((('*', (S(4), x)), False), (('k', 5), False)))), ('k', 42)); k = ('h', ('*', (I(4, 'lo'), I(5, 'lo'))))
    want = [('h', ('+', ((('h', ('*', (k, t))), False), (I(c), False)))) for c in range(3)]; M = alike(want, a, s); ok = [M is not None]; print('   it is the formula of this file, written out by hand: %s; the places %s' % (ok[0], {s.show(p): s.show(q) for p, q in sorted((M or {}).items())}))
    def bits(k, L, sets):
        C, passed, same = told_apart(L, sets, s); n = C['the same'] + C['told apart']; ok.append(n >= 100 and C['told apart'] >= .9 * n); print('%s one bit changed: %s; float groups that nothing compared here depends on: %s; the same:' % (k, dict(C), passed)); [print('   ', z) for z in same]
    bits('2.', L, lambda *a: (luma(*a),))
    turn = lambda x: {S(1): S(2), S(2): S(1)}.get(x, x) if x[0] == 's' else tuple(turn(z) if isinstance(z, tuple) else z for z in x); N = alike(want, [turn(z) for z in want], s); ok.append(N is None or any(p != v for p, v in N.items())); print("3. red's and green's weights exchanged: %s" % ('told apart' if ok[2] else 'NOT told apart'))
    r = [('h', ('+', ((('*', (k, t)), False), (I(c), False)))) for c in range(3)]; ok.append(alike(want, r, s) is None); print('4. one rounding less, h(k t) made in one with the sum: %s' % ('told apart' if ok[3] else 'NOT told apart'))
    E = live('e450fc'); A = stages(E, s); print("5. iOS's edr_scale as read, red: %s" % ' | '.join(s.show(x[0], 14) if x else 'NONE' for x in A)); ok.append([len(x) for x in A] == [3, 3, 3]); bits('6. edr_scale,', E, stages)
    print('TESTS PASSED; what passes as the same is to be looked at by hand' if all(ok) else 'NOT PASSED: %s' % ok); return not all(ok)


PRED = """Frozen before the run.
CONTROL: ctl_all has, word for word, the program capmat's `all` has. If not, nothing is said.
THE READER and what it stands on:
%(reader)s
Its tests, before this run, on iOS's two live programs:
%(tests)s
  What passes as the same, by hand: %(hand)s
WHAT IS ASKED:
  1. luma_boost: is one of l_k, l_v, l_a, l_m the live program's calculation? GOOD: its three channels are iOS's expressions, every rounding, with one map of places, and the numbers in its shared registers are
     iOS's at the mapped places.
  2. edr_scale: likewise e_k, e_v, e_a, e_m, in three stages of three channels: what goes into the first tables, into the second, and the end. GOOD: all three stages are iOS's.
     NOT SEEN by this reader, so not claimed by GOOD: the look-ups themselves (whole numbers), that black is asked of all three channels (it sees the last compare alone), what an XR texture would change.
  3. What does a discard change? d_yes against d_no: told word by word outside of the programs' own code: state, entries, data, stream. No bar: it is a look, to say what b20a27 and 80d4bb would cost.
For 1 and 2 a form that is not read, or whose texels come in halves, is not good. A good form is not proven: that takes a picture beside iOS's program.
EXPECTED: l_k good; e_k good or one rounding off at the end.
"""
README = '''capnext (written by pvr/sh/gencapnext.py, NOT run). Own GLSL, %(n)d fragment programs with a small vertex program, one job.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in neither push/captri nor push/captri_fstop (checked at build).
What for: iOS's luma_boost and edr_scale, 1.38 %% of run1's binds each, and what a discard changes in a pass (for b20a27 and 80d4bb, 2.9 %% together).
Needs what capfull had. Without it a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=%(n)d bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/capnext --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/capnext && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/capnext --phone /data/local/tmp/smeltcapnext
Time: about %(sec)d s.
After the run:  grep -l "OWN masks" out/*.out | wc -l  must print %(n)d
'''


def main(d):
    import glob
    t = open(os.environ['NEXT_TESTS']).read(); hand = os.environ['NEXT_HAND']
    if 'TESTS PASSED' not in t: raise SystemExit('NEXT_TESTS: a file with the output of `tests`, passed')
    cc.keep(); L = [dict(cc.S[0])] + shaders(); marked = [x['name'] for x in L if x.pop('mark', False)]; val = glob.glob(os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/shader-tools/*/spirv-val'))[0]
    cc.shaders = lambda: L; cc.README = README; cc.PRED = PRED % {'reader': '\n'.join('  %s  %s' % (sha(p), os.path.basename(p)) for p in READER), 'tests': '\n'.join('  ' + l for l in t.strip().split('\n')), 'hand': hand}; cc.main(d); d = os.path.abspath(d); note = []
    for n in marked: p = '%s/push/tex/%s/tri.frag.spv' % (d, n); b, k = mark(open(p, 'rb').read(), 'a'); open(p, 'wb').write(b); subprocess.run([val, '--target-env', 'vulkan1.1', p], check=True); note.append('MODULE %s %s, %d marks' % (n, sha(p), k))
    open(d + '/pred.txt', 'a').write('\n'.join(note) + '\n'); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(d + '/pred.txt')); print(open(d + '/pred.sha256').read().strip())


NUMBERS = {'S44': 0x3f372000, 'S45': 0x3e59c000, 'S46': 0x3d93e000, 'S47': 0x3f7e0000}               # iOS's: green, red, blue, and the curve's scale (its block in the cached compile)


def hold(p, places):
    """whether the numbers lie at these shared registers: {register: word}, one block of the dump"""
    b = open(p, 'rb').read(); r, w = sorted(places.items())[0]; i = b.find(struct.pack('<I', w))
    while i >= 0:
        if i % 4 == 0 and all(b[i + 4 * (q - r):i + 4 * (q - r) + 4] == struct.pack('<I', x) for q, x in places.items()): return True
        i = b.find(struct.pack('<I', w), i + 1)
    return False


def read2(d):
    """the second reader, written on 2026-12-24 AFTER the captures were seen: the first one missed that ours read the tile into R0 to R3 where a texel lay before (e_*), that the third channel may go out by a
    move of a whole register, and that the first factor of luma_boost, h(c a), is made in the per-draw program and comes as one constant. Taken for that, S1 (l_k) must be shown to be it: not by this reader"""
    import symrun as s
    out = d + '/out/%s.va.ta3d'; a = luma(live('4848f9'), s); A = stages(live('e450fc'), s)
    def halves(w):
        Q = []
        for i, g in enumerate(s.m.groups(w)):
            if g == s.m.END: break
            try: Q += [(k, x, i) for k, x, _ in s.parse(list(g) + list(s.m.END)) if k != 'other']
            except s.No: pass
        t = next(n for n, x in enumerate(Q) if x[0] == 'tile'); Q[t + 1:t + 1] = [('fill', (z, 600 + z), 92) for z in range(4)]; return s.run(Q, {})[0][:3]
    for st in 'kvam':
        b = halves(dump(out % ('l_' + st))); K = {q for x in b for q in leaves(x) if q[0] == 's'}
        for k in sorted(K):
            made = ('h', ('*', (('in', 9001, 'lo'), ('in', 9002, 'lo')))); put = lambda x: made if x == k else x if not x or x[0] in ('s', 'in') else tuple(put(y) if isinstance(y, tuple) else y for y in x); M = alike(a, [put(x) for x in b], s)
            if M: at = {int(s.show(v)[1:]): NUMBERS[s.show(q)] for q, v in M.items() if s.show(q) in NUMBERS}; print('l_%s: iOS\'s expression in three channels, if %s is h(c a); the numbers at %s: %s' % (st, s.show(k), sorted(at), hold(out % ('l_' + st), at))); break
        else: print('l_%s: another expression: %s' % (st, s.show(b[0], 12)))
    for st in 'kvam':
        w = dump(out % ('e_' + st)); E = [x for x in ends(w, s, False, True, tile=range(4)) if x[0] == 'h' and x[1][0] == '*']; has = lambda x, k: bool(x) and (x[0] == k or any(isinstance(y, tuple) and has(y, k) for y in x))
        B = [x for x in E if has(x, 'u')], [x for x in E if not has(x, 'u') and not has(x, 'tex')], halves(w)
        for n, x, y in zip(('first tables', 'second tables', 'the end'), A, B): print('e_%s %-13s %s' % (st, n + ':', "iOS's" if alike(x, y, s) else 'another: %s' % ' | '.join(s.show(q, 14) for q in y)))


def leaves(x):
    if not x: return
    if x[0] in ('s', 'in'): yield x; return
    for y in x:
        if isinstance(y, tuple): yield from leaves(y)


def recs(p):
    b = open(p, 'rb').read(); i = 0; L = {}
    while i + 24 <= len(b): va, n, _ = struct.unpack_from('<3Q', b, i); L[va] = b[i + 24:i + 24 + n]; i += 24 + n
    return L


def read(d, verbose):
    import learn, symrun as s
    t = open(d + '/pred.txt').read()
    if open(d + '/pred.sha256').read().split()[0] != sha(d + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    if any(sha(p) not in t for p in READER): raise SystemExit('the reader is not the frozen one')
    out = d + '/out/%s.va.ta3d'; ctl = dump(out % 'ctl_all') == [x for g in learn.program(P + '/capmat/out/all.va.ta3d') for x in g]; print('CONTROL word for word: %s' % ctl)
    if not ctl: print('NOTHING IS SAID'); return 1
    a = luma(live('4848f9'), s); A = stages(live('e450fc'), s)
    for st in 'kvam':
        try:
            w = dump(out % ('l_' + st)); b = luma(w, s); M = alike(a, b, s); at = {int(s.show(v)[1:]): NUMBERS[s.show(k)] for k, v in (M or {}).items() if s.show(k) in NUMBERS}
            print('l_%s %3d words: %s' % (st, len(w), 'another expression: %s' % (s.show(b[0], 12)[:300] if b else 'none with a texel') if M is None else 'GOOD' if len(at) == 4 and hold(out % ('l_' + st), at) else 'iOS\'s expression, but the numbers are not found at %s' % at) + (' %s' % {s.show(k): s.show(v) for k, v in M.items()} if M and verbose else ''))
        except (s.No, s.Fork, ValueError, KeyError, IndexError) as q: print('l_%s not read: %s' % (st, str(q)[:200]))
    for st in 'kvam':
        try:
            w = dump(out % ('e_' + st)); B = stages(w, s); R = [alike(x, y, s) is not None for x, y in zip(A, B)]; print('e_%s %3d words: first tables, second tables, the end as iOS\'s: %s%s' % (st, len(w), R, ' GOOD' if all(R) else ''))
            for k, (x, r) in enumerate(zip(B, R)):
                if not r: print('      %s: %s' % (('first', 'second', 'end')[k], s.show(x[0], 12)[:300] if x else 'none'))
        except (s.No, s.Fork, ValueError, KeyError, IndexError) as q: print('e_%s not read: %s' % (st, str(q)[:200]))
    print('the discard: words that differ, d_no then d_yes; programs %d and %d words' % (len(dump(out % 'd_no')), len(dump(out % 'd_yes')))); X, Y = recs(out % 'd_no'), recs(out % 'd_yes'); n = 0
    for va in sorted(set(X) | set(Y)):
        if va >> 32 == 0xe0: continue
        if va not in X or va not in Y: print('   a block at %#x in one alone' % va); continue
        for i in range(0, min(len(X[va]), len(Y[va])) - 3, 4):
            if X[va][i:i + 4] != Y[va][i:i + 4]:
                n += 1
                if n <= 60: print('   %#x  %s  %s' % (va + i, X[va][i:i + 4][::-1].hex(), Y[va][i:i + 4][::-1].hex()))
    print('   %d words' % n); return 0


if __name__ == '__main__':
    A = sys.argv[1:]
    if A == ['tests']: sys.exit(tests())
    if len(A) > 1 and A[0] == 'read': sys.exit(read(os.path.abspath(A[1]), '-v' in A))
    if len(A) == 2 and A[0] == 'read2': sys.exit(read2(os.path.abspath(A[1])))
    if len(A) != 1 or A[0] == 'read': raise SystemExit(__doc__)
    sys.exit(main(A[0]))
