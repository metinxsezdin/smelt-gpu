"""The tail of a fragment program as a graph of values: sums, limits and choices by a predicate, for programs judge.py refuses (the dithers) (2026-12-24).

graph(words)   [r, g, b, a] before the write. A value chosen by a predicate has the predicate in it; fma is one operation, not mul and add; a half result is ('H', x).
alike(a, b)    one naming of a's leaves that makes the four values b's: mul, the factors of fma, add, min and max commute, nothing else does. A pixel's input is a half in both or in
               neither. Returns the naming, or None.
What stands before the tail is not compared: which value a leaf has must be shown otherwise, and so must the numbers behind shared registers.
Tested once, blind, against a bar frozen before this file existed (learn4work/ditherbar.txt, freezeS.txt, 2026-12-24): 29 dither programs of capfac2, capfac3, twins1, twins2b,
twins3 and learn9: 12 not alike, 17 refused, none called the same. None of them was the live one by its pictures but quant's three, which are refused, so the test shows only
that it does not say yes wrongly (one of the 12 is a single pixel off). That it says yes rightly was seen on live1 and twins4's xr alone, which it was made from."""
import concurrent.futures, inspect, sys, os
sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')]
import fdec, judge
from judge import No

HALVES = ('lo', 'hi')


def H(x): return x if x[0] == 'H' or x[0] == 'leaf' and x[2] in HALVES or x[0] == 'K' and not x[2] else ('H', x)


def graph(words):
    G = judge.groups(words); end = next((i for i, g in enumerate(G) if g == (0x800101dc,)), None)
    if end is None: raise No('no end')
    after = G[end+1:]
    if len(after) != 2 or len(after[0]) != 1 or after[0][0] >> 16 & 0x12 != 0x12 or after[0][0] & 0xff not in (0x6a, 0xea, 0xaa): raise No('a write of another form')
    a = end
    while a and judge.isf(G[a-1]): a -= 1
    if a == end: raise No('no tail')
    R, I, P = {}, {}, None

    def read(o):
        if o[0] == 'K': x, neg, ab = ('K', o[1][0], o[1][1], o[1][2]), o[2], o[3]
        else:
            bank, n, t, neg, ab = o; s = I if bank == 'I' else R
            if t == 'x2': raise No('a pair read')
            if bank == 'S': x = ('leaf', 'S%d' % n, t)
            elif bank not in 'RI': raise No('bank ' + bank)
            elif (n, t) in s: x = s[(n, t)]
            elif any((n, q) in s for q in ('lo', 'hi', 'f32')): raise No('a register read otherwise than written')
            else: x = ('leaf', bank + str(n), t)               # I: handed on by the group before the tail
        if ab: x = ('abs', x)
        return ('neg', x) if neg else x

    def write(s, n, t, x):
        for p in ('lo', 'hi', 'f32') if t == 'f32' else (t, 'f32'): s.pop((n, p), None)
        s[(n, t)] = x

    for g in G[a:end]:
        try: d = fdec.decode(g, (55, 56))
        except fdec.Open as e: raise No('a group of the tail: ' + str(e)[:30])
        if d.get('floor') or 'signs' in d: raise No('floor, or two signs')
        op = d['op']
        if op == 'cmp':
            if 'hand' in d: raise No('a compare that hands on')
            q = ('cmp', d['cond'], read(d['A']), read(d['C']))
            if 'ifp' not in d: P = q
            elif P is None: raise No('a predicate from before the tail')
            else: P = ('and' if d['ifp'] else 'or', P, q)      # done only where it holds (does not hold): else it stays what it is
            continue
        if 'ifp' in d: raise No('a result only where the predicate holds')
        if d.get('fwd') == (5, 8): raise No('handed on without bit 18')
        if op == 'mov': x = read(d['C'])
        elif op == 'mul': x = ('mul', read(d['A']), read(d['B']))
        elif op == 'fma': x = ('fma', read(d['A']), read(d['B']), read(d['C']))
        elif op in ('add', 'min', 'max'):
            x = (op, read(d['A']), read(d['C']))
            if op == 'add' and x[1][:2] == ('K', 0): x = x[2]   # -0 + x, as judge.py has it
        elif op == 'sel':
            if P is None: raise No('a predicate from before the tail')
            x = ('sel', P, read(d['A']), read(d['C']))
        else: raise No('operation ' + op)
        if d.get('sat'): x = ('sat', x)
        n, t = d['D']
        if t == 'x2': raise No('a pair made')
        if t != 'f32': x = H(x)
        h = d.get('hand')
        if h:
            if h != 'D' and d[h][0] != 'K' and d[h][2] == 'x2': raise No('a pair handed on')
            v, ty = (x, t) if h == 'D' else (read(d[h]), 'f32' if d[h][0] == 'K' else d[h][2])
        write(I if 'fwd' in d else R, n, t, x)
        if h: write(I, d['place'], ty, v)
    f = judge.first(after[0][0]); out = [R.get((f + k // 2, HALVES[k % 2])) for k in range(4)]
    if None in out: raise No('an output the tail does not write')
    return out


COMMUTE = ('mul', 'add', 'min', 'max')


def alike(a, b):
    """leaves of a -> leaves of b, one to one"""
    def go(todo, N, B, done):
        if not todo: return N
        (x, y), todo = todo[0], todo[1:]
        if (x, y) in done: return go(todo, N, B, done)
        if x[0] == 'leaf' or y[0] == 'leaf':
            if x[0] != y[0]: return None
            k, l = x[1:], y[1:]
            if N.get(k, l) != l or B.get(l, k) != k: return None
            const = k[0][0] == 'S' or l[0][0] == 'S'            # a constant of the draw may be loaded as a half or not, into whichever register
            if k[0][0] == 'S' and l[0][0] != 'S': return None
            if not const and (k[1] == 'f32') != (l[1] == 'f32'): return None
            return go(todo, {**N, k: l}, {**B, l: k}, done | {(x, y)})
        if x[0] != y[0] or len(x) != len(y): return None
        if x[0] == 'K': return go(todo, N, B, done) if x == y else None
        done = done | {(x, y)}                                 # once its parts agree under a naming they do under every longer one; if they do not, this way ends
        if x[0] in COMMUTE: ways = [[(x[1], y[1]), (x[2], y[2])], [(x[1], y[2]), (x[2], y[1])]]
        elif x[0] == 'fma': ways = [[(x[1], y[1]), (x[2], y[2]), (x[3], y[3])], [(x[1], y[2]), (x[2], y[1]), (x[3], y[3])]]
        elif x[0] == 'cmp': ways = [[(x[2], y[2]), (x[3], y[3])]] if x[1] == y[1] else []
        else: ways = [list(zip(x[1:], y[1:]))]
        for w in ways:
            n = go(w + todo, N, B, done)
            if n is not None: return n
        return None
    return go(list(zip(a, b)), {}, {}, frozenset())


def show(x):
    if x[0] == 'leaf': return x[1] + ('' if x[2] == 'f32' else '.' + x[2])
    if x[0] == 'K': return 'K%d' % x[1]
    if x[0] == 'cmp': return '(%s %s %s)' % (show(x[2]), x[1], show(x[3]))
    return '%s(%s)' % (x[0], ', '.join(map(show, x[1:])))
