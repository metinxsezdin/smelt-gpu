#!/usr/bin/env python3
"""That the captured form of iOS's colour matrix (capmat `all`), and our program made of it, compute what iOS's live program 89802d computes: as expressions with every rounding, no numbers.
usage: symmatrix.py [WORDS]    WORDS: a file with our program's words in hex (MATRIXFRAG_OUT of compiler/tests/matrixfrag_e2e.rs), or tri_va.bin of a job, in which it is looked for; without it
                               the captured form alone
       symmatrix.py changes    the test of the test: the live program with one bit changed, for every bit of a register's number, type or sign in every calculation behind the tile's mark
Needs $PVRSP/capmat and $PVRSP/hybrid/vert/livefrag/matrix.tsv (the vendor's words, on this Mac alone). What is cut off: the texel's place and its sampling, and
the read of colour 0 from the tile, which fills registers 0 to 3 in both (compiler/src/matrixfrag.rs, ReadColour0, Unpack). It prints how much is compared, and the map of places held against what lies
there: a place of the live program is a load (Lgroup+register, l and h its halves) or a register that the tile or the texel filled. Exit 0 only if all of it is as it must be."""
import inspect, os, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import learn, symrun as s
sys.setrecursionlimit(100000); P = os.environ['PVRSP']
LEAST = 60                                                      # calculations that must be compared, on each side
# What lies where. The captured form: its shader's block, unpacked by the vendor's per-draw program (compiler/src/matrixfrag.rs, CAPTURED). Bytes are iOS's, of buffer 1.
OURS = {'S0': 'factor in (150)', 'S17': 'limit (136)', 'S18': 'factor out (148)', 'S23h': 'way (138)', 'S50': 'least alpha', 'S51': '-0.75', 'R0': 'red', 'R1': 'green', 'R2': 'blue', 'R3': 'alpha', 'R7': "the texel's alpha"}
OURS.update({'S%d' % (1 + 4 * r + c): 'matrix row %d %s (%d)' % (r, 'rgba'[c], 96 + 8 * r + 2 * c) for r in range(4) for c in range(4)}); OURS.update({n: 'matrix row 4 %s (%d)' % ('rgba'[c], 128 + 2 * c) for c, n in enumerate(('S19l', 'S21h', 'S20l', 'S22h'))})
# The live program: its loads in the order of their address numbers. Rows are two registers; that a load is this row is what matpic's picture showed (below).
LIVE = {'S72': 'least alpha', 'S73': '-0.75', 'R0': 'red', 'R1': 'green', 'R2': 'blue', 'R3': 'alpha', 'R17': "the texel's alpha", 'L3+0l': 'factor in (150)', 'L9+0l': 'limit (136)', 'L9+0h': 'way (138)', 'L105+0l': 'factor out (148)'}
LIVE.update({'L%d+%d%s' % (4 + r, c // 2, 'lh'[c % 2]): 'matrix row %d %s (%d)' % (r, 'rgba'[c], 96 + 8 * r + 2 * c) for r in range(5) for c in range(4)})


def compare(name, words, names, live):
    A, B = s.behind_the_tile(s.parse(words), range(4)), s.behind_the_tile(live, range(4)); n = s.work(A), s.work(B); print('%s: %d calculations against %d of the live program' % (name, *n))
    if min(n) < LEAST: print('  too few to say anything'); return False
    ways = [len(s.ways(x)) for x in (A, B)]; ok, places = s.equal(A, B); print('  ways through them: %d and %d; %s' % (*ways, 'THE SAME expressions in all of them, a pair summed in one rounding or in two' if ok else 'NOT THE SAME: ' + places))
    if not ok: return False
    bad = 0
    for a, b in sorted((s.show(a), s.show(b)) for a, b in places.items()):
        good = names.get(a) is not None and names.get(a) == LIVE.get(b); bad += not good
        print('  %-6s %-8s %s' % (a, b, names.get(a) if good else 'WRONG: here %s, there %s' % (names.get(a), LIVE.get(b))))
    missing = set(names.values()) - {names.get(s.show(a)) for a in places}; print('  %d places, %d wrong, not asked for: %s' % (len(places), bad, sorted(missing) or 'none')); return not bad and not missing


def picture(live):
    """the live program's words, with its loads filled in this order, against the one picture the vendor drew of the captured form before this was written: matpic's way 0"""
    p = P + '/matpic/out/path0.bgra'; q = P + '/matpic2/twelve0.cells'
    if not (os.path.exists(p) and os.path.exists(q)): print('no picture: the names of the live places rest on the function alone'); return True
    g, c = open(p, 'rb').read(), open(q, 'rb').read(); mid = [((6 * y + 3) * 780 + 6 * x + 3) * 4 for y in range(290) for x in range(130)]; n = sum(g[i:i + 4] == c[4 * k:4 * k + 4] for k, i in enumerate(mid))
    print("the live program's words run on numbers with these places give matpic's picture of the captured form in %d of %d cells" % (n, len(mid))); return n == len(mid)


def judge(live):
    """compare(), without a word: for the changed programs"""
    A, B = CAPTURED, s.behind_the_tile(s.parse(live), range(4)); ok, places = s.equal(A, B)
    return ok, ok and all(OURS.get(s.show(a)) is not None and OURS.get(s.show(a)) == LIVE.get(s.show(b)) for a, b in places.items())


class Late(Exception): pass


def change(j):
    import signal
    def late(*a): raise Late()
    i, what, bit = j; G = [list(g) for g in s.m.groups(WORDS)]; g = G[i]
    if len(g) < 3: g[-1] &= 0x7fffffff; g += [0x400808, 0x400][len(g) - 1:]; g[-1] |= 1 << 31                # the short form of a group is the long one with these bits
    g[bit // 32] ^= 1 << bit % 32; signal.signal(signal.SIGALRM, late); signal.alarm(20)
    try: r = judge([w for g in G for w in g])
    except (s.No, ValueError, KeyError, StopIteration, TypeError): r = None
    except Late: r = 'late'
    signal.alarm(0); return j, r


def changes(live):
    import collections, fdec, multiprocessing
    global WORDS, CAPTURED
    WORDS = live; CAPTURED = s.behind_the_tile(s.parse([w for g in learn.program(P + '/capmat/out/all.va.ta3d') for w in g]), range(4)); G = s.m.groups(live); b = G.index(s.m.TILE); J = []
    for i, g in enumerate(G):
        if i <= b or not s.m.isf(g): continue
        d = s.m.dec(g)
        for q in 'ABCD':
            if q in d and d[q][0] != 'K' and q not in d.get('extra', ''):
                J += [(i, q, x) for x in (*fdec.IDX[q], fdec.F32[q], fdec.HI[q], *([fdec.ABS[q]] if q in fdec.ABS else []), *([fdec.NEG[q]] if q in fdec.NEG else []))]
    with multiprocessing.get_context('fork').Pool(5) as p: R = p.map(change, J, 8)
    C = collections.Counter('no program any more' if r is None else r if r == 'late' else 'told apart' if not r[0] else 'the same, and every place right' if r[1] else 'told apart by the places' for _, r in R)
    print(len(J), 'programs with one bit changed:', dict(C))
    for (i, q, x), r in R:
        if r and r != 'late' and r[1]: print('  the same: group %d, operand %s, bit %d: %s' % (i, q, x, {k: v for k, v in s.m.dec(G[i]).items() if k in 'ABCD' or k == 'op'}))


if __name__ == '__main__':
    words = lambda p: [int(x, 16) for x in open(p).read().split()]
    def ours(p):
        import hashlib, struct
        if not p.endswith('.bin'): return words(p)
        b = open(p, 'rb').read(); end = struct.pack('<I', 0x8000031c); i = b.find(end)
        while i >= 0:
            q = b[i - 724:i + 4]
            if hashlib.sha256(q).hexdigest() == 'd4550f2ee99ebb62644249fc5b22a093076642e72d0ae28e62dd6299deddb90b': return list(struct.unpack('<182I', q))
            i = b.find(end, i + 1)
        raise SystemExit(p + ': our program is not in it')
    if sys.argv[1:] == ['changes']: changes([int(x, 16) for x in next(l for l in open(P + '/hybrid/vert/livefrag/matrix.tsv') if l.startswith('89802d')).rstrip('\n').split('\t')[3].split()]); sys.exit()
    live = s.parse([int(x, 16) for x in next(l for l in open(P + '/hybrid/vert/livefrag/matrix.tsv') if l.startswith('89802d')).rstrip('\n').split('\t')[3].split()])
    ok = compare('captured form', [w for g in learn.program(P + '/capmat/out/all.va.ta3d') for w in g], OURS, live) & picture(live)
    if len(sys.argv) > 1:
        # Our program: the texture's pair, then one block (compiler/src/matrixfrag.rs, DRAW).
        D = {'S2': OURS['S0'], 'S19': OURS['S17'], 'S20': OURS['S18'], 'S23h': OURS['S23h'], 'S24': 'least alpha', 'S25': '-0.75', **{k: v for k, v in OURS.items() if k[0] == 'R'}, **{'S%d' % (3 + k): OURS['S%d' % (1 + k)] for k in range(16)},
             'S21l': OURS['S19l'], 'S21h': OURS['S21h'], 'S22l': OURS['S20l'], 'S22h': OURS['S22h']}
        ok &= compare('our program', ours(sys.argv[1]), D, live)
    print('ALL AS IT MUST BE' if ok else 'NOT SHOWN'); sys.exit(not ok)
