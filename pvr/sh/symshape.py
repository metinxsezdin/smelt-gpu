#!/usr/bin/env python3
"""That our program of iOS's rounded shape (3f294e; compiler/src/inplacefrag.rs) computes what iOS's live program computes where the flags in byte 153 of buffer 1 are 0: as expressions with every
rounding, no numbers.
usage: symshape.py SHAPE       a file with our words in hex (INPLACE_OUT of compiler/tests/inplacefrag_e2e.rs)
       symshape.py changes SHAPE   the test of the test: our program with one bit changed, for every bit of a register's number, type or sign in every calculation
Cut off in the live program: the arms with the gamma tables, each behind a jump that asks for a flag of that byte; the fallbacks that sample a colour instead of reading it in place; and in both how the
colours get into their registers. The places are held against what lies there: loads (Lgroup+register), numbers (S), the colours. Needs the vendor's words, on this Mac alone."""
import collections, glob, inspect, multiprocessing, os, signal, struct, sys   # inspect first of what the tools folder shadows: it has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import symrun as s
sys.setrecursionlimit(100000); P = os.environ['PVRSP']; LEAST = 50
rgba = lambda n, l: {k: 'colour %d %s' % (n, c) for k, c in zip(l, 'rgba')}
NUMBERS = dict(stretch=0x3fc3ab4b, shift=0xbf075697, c4=0x3f6d11e0, c3=0x4049fc11, scale=0x3f277765, offset=0x3eb11136, c2=0xc06909c0, c1=0x3fa24ecf, c0=0x3e897ce5)
EDGE = ['bound x0 (192)', 'bound y0 (196)', 'bound x1 (200)', 'bound y1 (204)']
# The colours go by numbers of their own, 600 to 603 and, in halves, 610 and 611: their registers held the place before.
C0, C1 = (lambda r: [(r + i, 600 + i) for i in range(4)]), (lambda r: [(r + i, 610 + i) for i in range(2)])
BOTH = {**rgba(0, ['R%d' % (600 + i) for i in range(4)]), **rgba(1, ('R610l', 'R610h', 'R611l', 'R611h')), 'R999': 'the coverage'}
OURS = {'S0': 'scale of colour 0 (150)', 'S1': 'scale of colour 1 (146)', 'S2': 'scale out (148)', 'S3': 'corner, y larger (0)', 'S4': 'corner, x larger (4)', **{'S%d' % (5 + i): x for i, x in enumerate(EDGE)},
        **{'S%d' % (9 + i): x for i, x in enumerate(('stretch', 'shift', 'c4', 'c3', 'scale', 'offset', 'c2', 'c1', 'c0'))}, 'R0': 'place x', 'R1': 'place y', **BOTH}


def numbers():
    """iOS's numbers in the live program's shared registers: they lie in one block of the pipeline's cached compile, whose first word goes to register 42 [reading: the nine fit that]. The cache's list
    names two files for this pipeline, and both have the same block; a third file of another pipeline has the same program with its block in another order, which must be loaded in pieces"""
    import pickle
    want = {v: k for k, v in NUMBERS.items()}; r = []
    for w, q in pickle.load(open(P + '/learn4work/uipl3.pkl', 'rb'))['3f294e'].items():
        for f in q['files'] if list(w) == live() else []:
            b = open(P + '/uicache3/' + f, 'rb').read(); i = b.find(struct.pack('<2I', NUMBERS['stretch'], NUMBERS['shift'])); r.append({42 + k: want[x] for k, x in enumerate(struct.unpack_from('<16I', b, i)) if x in want})
    if not r or any(x != r[0] for x in r) or sorted(r[0].values()) != sorted(NUMBERS): raise SystemExit('the live compile is not in the cache as it was: %s' % r)
    return r[0]


def live(): l = next(l for l in open(P + '/hybrid/vert/livefrag/matrix.tsv') if l.startswith('3f294e')); return [int(x, 16) for x in l.rstrip('\n').split('\t')[3].split()]


def keep(words, cut, colours):
    """the program without the groups in `cut`; an arm that is cut begins with a jump and ends where it joins. colours: [(group, registers filled there)]"""
    G = s.m.groups(words); out = []
    for a, b in cut:
        if G[a][0] & 0x3ff == 0x1c and (len(G[a]) != 2 or G[b][0] & 0x7fffffff not in (0x69c, 0xa9c)): raise SystemExit('an arm that is none: %d to %d' % (a, b))
    for i, g in enumerate(G):
        for at, regs in colours: out += [('fill', r, i) for r in regs] if i == at else []
        if g == s.m.END: break
        if not any(a <= i <= b for a, b in cut): out += [(k, d, i) for k, d, _ in s.parse(list(g) + list(s.m.END))]
    return [x for x in out if x[0] != 'other']


def ours(words): G = s.m.groups(words); t = G.index(s.m.TILE); return keep(words, [], [(t + 1, C1(4)), (t + 3, C0(0))]), t
def last_sat(P, before): return [i for k, d, i in P if k == 'f' and d.get('sat') and i < before][-1]
def ends(l): return [('R', n, h) for n, h in l]


def expressions(P, end, cover): x = {}; return [None, *s.run(P, {}, False, ends(end), {cover: (999, x)})[0]], x


def judge(words, B, there, tell=False, fast=False):
    O, t = ours(words); (u, x), (v, y) = expressions(O, ((1, 'lo'), (1, 'hi'), (2, 'lo'), (2, 'hi')), last_sat(O, t)), expressions(B, ((0, 'lo'), (0, 'hi'), (1, 'lo'), (1, 'hi')), last_sat(B, 73)); u[0], v[0] = x[999], y[999]
    n = s.work(O), s.work(B)
    if fast: return [one_form(z, OURS) for z in u] == [one_form(z, there) for z in v]
    # The places are fixed first, by what lies in them: the expressions must fit them.
    leaf = lambda a: ('in', 1000 + 10 * int(a[1:].split('+')[0]) + int(a.split('+')[1].rstrip('lh')), {'l': 'lo', 'h': 'hi'}.get(a[-1], 'f32')) if a[0] == 'L' else ({'R': 'in', 'S': 's'}[a[0]], int(a[1:].rstrip('lh')), {'l': 'lo', 'h': 'hi'}.get(a[-1], 'f32'))
    back = {x: a for a, x in there.items()}; M = ({leaf(a): leaf(back[x]) for a, x in OURS.items()}, {leaf(back[x]): leaf(a) for a, x in OURS.items()}); left = [300000]
    def used(z, seen):
        if z[0] in s.GIVEN: seen.add(s.show(z)); return
        for q in z[1:]:
            if isinstance(q, tuple) and q: [used(k if isinstance(k[0], str) else k[0], seen) for k in ((q,) if isinstance(q[0], str) else q) if isinstance(k, tuple)]
    N = next(s.every(tuple(u), tuple(v), M), None); ok = N is not None and N == M
    if tell:
        seen = set(); [used(z, seen) for z in u]; print('shape: %d calculations against %d of the live program' % n)
        print('  THE SAME expressions, the coverage and the four channels, with these places:' if ok else '  NOT THE SAME with the places as they are')
        for a in OURS: print('  %-6s %-8s %s%s' % (a, back[OURS[a]], OURS[a], '' if a in seen else '   NOT ASKED FOR'))
        ok = ok and min(n) >= LEAST and seen == set(OURS); print('  %d places' % len(seen))
    return ok


class Late(Exception): pass


def one_form(x, name):
    """an expression with every place named and the operands of a sum, a product, a maximum and a minimum in one order, a sum's sign drawn out: two are the same by symrun's rules, the places given, if and
    only if these are equal. For the changed programs: the search for places has nothing to find there and may take very long to say no"""
    memo = {}
    def go(x):
        if x in memo: return memo[x]
        k = x[0]
        if k in s.GIVEN: y = ('place', name.get(s.show(x), s.show(x)))
        elif k in ('*', 'max', 'min'): y = (k, tuple(sorted(map(go, x[1]), key=repr)))
        elif k == '+': y = (k, tuple(sorted(((go(v), n) for v, n in x[1]), key=repr)))
        elif k == 'cmp' and x[1] == 'eq': y = (k, 'eq', *sorted(map(go, x[2:]), key=repr))
        else: y = tuple(go(z) if isinstance(z, tuple) and z and isinstance(z[0], str) else tuple(map(go, z)) if isinstance(z, tuple) and z and isinstance(z[0], tuple) else z for z in x)
        neg = y[0] == 'neg'; z = y[1] if neg else y
        if z[0] in ('f', 'h') and z[1][0] == '+':                            # -(a - b) is b - a: the first term gets no sign
            t = z[1][1]; flip = t[0][1]; z = (z[0], ('+', tuple(sorted(((v, n != flip) for v, n in t), key=repr)))); y = ('neg', z) if neg != flip else z
        memo[x] = y; return y
    return go(x)


def change(j):
    def late(*a): raise Late()
    i, q, bit = j; G = [list(g) for g in s.m.groups(WORDS)]; g = G[i]
    if len(g) < 3: g[-1] &= 0x7fffffff; g += [0x400808, 0x400][len(g) - 1:]; g[-1] |= 1 << 31
    g[bit // 32] ^= 1 << bit % 32; signal.signal(signal.SIGVTALRM, late); signal.setitimer(signal.ITIMER_VIRTUAL, 4)
    try: r = judge([w for g in G for w in g], LIVE, THERE, fast=True)
    except (s.No, ValueError, KeyError, StopIteration, TypeError, IndexError): r = None
    except Late: r = 'late'
    signal.setitimer(signal.ITIMER_VIRTUAL, 0); return j, r


if __name__ == '__main__':
    WORDS = [int(x, 16) for x in open(sys.argv[-1]).read().split()]
    # Live groups 38 to 43: the reads of colour 0 and the two fallbacks; 73 to 111 and 119 to 156: the tables' arms.
    LIVE = keep(live(), [(38, 43), (73, 111), (119, 156)], [(33, C1(2)), (43, C0(5))])
    THERE = {**{'L4+%d' % i: x for i, x in enumerate(EDGE)}, 'L5+0': OURS['S3'], 'L5+1': OURS['S4'], 'L6+0l': OURS['S0'], 'L8+0l': OURS['S1'], 'L157+0l': OURS['S2'], **{'S%d' % n: x for n, x in numbers().items()}, 'R5': 'place x', 'R6': 'place y', **BOTH}
    if len(sys.argv) == 2: ok = judge(WORDS, LIVE, THERE, True) and judge(WORDS, LIVE, THERE, fast=True); print('ALL AS IT MUST BE' if ok else 'NOT SHOWN'); sys.exit(not ok)
    import fdec
    J = []
    for i, g in enumerate(s.m.groups(WORDS)):
        if not s.m.isf(g): continue
        d = s.m.dec(g)
        for q in 'ABCD':
            if q in d and d[q][0] != 'K': J += [(i, q, x) for x in (*fdec.IDX[q], fdec.F32[q], fdec.HI[q], *([fdec.ABS[q]] if q in fdec.ABS else []), *([fdec.NEG[q]] if q in fdec.NEG else []))]
    with multiprocessing.get_context('fork').Pool(2) as p: R = list(p.imap_unordered(change, J, 8))
    C = collections.Counter('no program any more' if r is None else r if r == 'late' else 'the same' if r else 'told apart' for _, r in R); print(len(J), 'programs with one bit changed:', dict(C))
    for (i, q, x), r in R:
        if r is True: print('  the same: group %d, operand %s, bit %d: %s' % (i, q, x, {k: v for k, v in s.m.dec(s.m.groups(WORDS)[i]).items() if k in 'ABCD' or k in ('op', 'sat')}))
