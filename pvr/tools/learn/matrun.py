#!/usr/bin/env python3
"""Runs whole fragment programs of the colour matrix's shape on numbers: float groups with halves, the choice by a predicate, blocks that are skipped, reciprocals (2026-12-24).
Used by pvr/sh/gencapmat.py.

To fdec.py's fields it adds three, each a reading of the live program 89802d:
 - bit 42 is the 16 of the result register's number (captures of ours: all of 16 to 31, 103 values, 99 of them read later);
 - bank bits 1 0 with the third one set: the value a move with a test hands on [reading, live programs alone];
 - operation bits 17 and 49: that move: it asks whether the value is > 0 [reading, 116 times in live programs, one capture].
An addition of a register pair and a half into one half adds all three. Whether it rounds in between no word says: TWICE chooses, and a comparison must hold both ways.
A reciprocal's registers: result in bits 7, 8, 16, 20, source in 9, 13, 19, 22 (ours and live: where the two differ the source is what the last maximum wrote, and the
result is what is read). Its form of two words works only if the last compare held [reading]. RCP chooses how exact it is; a comparison must hold for each."""
import inspect, itertools, os, random, struct, sys
from fractions import Fraction as F
sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')]
import fdec, norm

TILE, END = (0x800101dc,), (0x8000031c,)
BANKS = {'A': (11, 15, 30), 'B': (1, 43, 34), 'C': (2, 35, 36)}
K = {0: 0.0, 1: 1.0, 38: None, 40: 2.0, 42: 0.5}


class No(Exception): pass


def groups(w):
    g, c = [], []
    for x in w:
        c.append(x)
        if x >> 31: g.append(tuple(c)); c = []
    return g


def isf(g): return norm.cls(g) == 'float' and not (len(g) == 1 and g[0] & 15 == 10)


def dec(g):
    """fdec's reading with the three fields above"""
    w = list(g)
    if len(w) < 3:
        w[-1] &= 0x7fffffff; w += [0x400808, 0x400][len(w) - 1:]; w[-1] |= 1 << 31
    b = sum(v << 32 * i for i, v in enumerate(w)); up = b >> 42 & 1; b &= ~(1 << 42); extra = []
    for k, (p, q, h) in BANKS.items():
        if b >> h & 1 and b >> p & 1 and not b >> q & 1: extra.append(k); b &= ~(1 << h | 1 << p)
    test = {p for p in (7, 13, 17, 44, 45, 48, 49, 53, 61, 62) if b >> p & 1} == {17, 49}
    if test: b &= ~(1 << 49)
    # bit 61: 1.0 where the comparison holds, else 0.0; which one: fdec's table without bit 45, the register's here; bit 53: the other way round (`step`: 4 captures, only with <)
    made = None
    if all(b >> p & 1 for p in (13, 17, 61)) and not b >> 7 & 1 and not b >> 62 & 1:
        made = SET.get(tuple(p for p in (44, 48, 49) if b >> p & 1))
        if made is None: raise No('a comparison made into a number, of another kind')
        made = (made, bool(b >> 53 & 1)); b = b & ~(1 << 61 | 1 << 49) | 1 << 44 | 1 << 48 | 1 << 53           # read as a maximum of the same two
    try: d = fdec.decode(tuple(b >> 32 * i & 0xffffffff for i in range(3)), (55, 56))
    except fdec.Open as e: raise No(str(e))
    if up:
        if 'D' not in d or 'fwd' in d: raise No('bit 42 without a register')
        d['D'] = (d['D'][0] + 16, d['D'][1])
    for k in extra:
        if k in d: d[k] = ('X',) + d[k][1:]
    if test: d['test'] = True
    if made: d['op'] = 'set'; d['cond'], d['inv'] = made
    return d


# 2,064 programs of ours have 90 such groups, their sources ask for just these
SET = {(44, 48, 49): 'lt', (44, 49): 'le', (49,): 'gt', (48, 49): 'ge', (): 'ne'}
def r32(x): return exact(F(x), 24, -126)
def exact(x, bits, least):
    """an exact number rounded once"""
    if x == 0: return 0.0
    s, a = (-1 if x < 0 else 1), abs(x); e = a.numerator.bit_length() - a.denominator.bit_length()
    if F(2) ** e > a: e -= 1
    e = max(e, least); q = a / F(2) ** (e - bits + 1); n = q.numerator // q.denominator; d = q - n
    if d > F(1, 2) or d == F(1, 2) and n & 1: n += 1
    return s * float(n * F(2) ** (e - bits + 1))
# A half of one operation is rounded to f32 first [matpic path 0: four ties of 37,700 cases]. Off by default: the packages up to matpic were made without it.
BY_F32 = False
def h16(x): return exact(F(exact(F(x), 24, -126)) if BY_F32 else F(x), 11, -14)
def fast(x, half): return struct.unpack('<e', struct.pack('<e', struct.unpack('<f', struct.pack('<f', x))[0] if BY_F32 else x))[0] if half else struct.unpack('<f', struct.pack('<f', x))[0]   # x: an exact double
def fb(x): return struct.unpack('<I', struct.pack('<f', x))[0]
def hb(x): return struct.unpack('<H', struct.pack('<e', x))[0]
def bf(w): return struct.unpack('<f', struct.pack('<I', w))[0]
def bh(w): return struct.unpack('<e', struct.pack('<H', w & 0xffff))[0]


RCP = {'exact': lambda x: r32(F(1) / F(x)), 'up': lambda x: bf(fb(r32(F(1) / F(x))) + 1), 'down': lambda x: bf(fb(r32(F(1) / F(x))) - 1)}


def parse(words):
    """[(kind, ..)] of what is behind the reads: the float groups, the reciprocals, the blocks, and the halves the write takes"""
    G = groups(words); end = G.index(END); out = []
    for i, g in enumerate(G[:end]):
        x = g[0]
        if isf(g):
            out.append(('f', dec(g), i))
        elif g == TILE: out.append(('tile', None, i))
        elif x & 0x3f == 0x1a:
            if len(g) > 1 and g[1:] != (0x80000220,): raise No('a reciprocal of another form')
            two = [sum((x >> b & 1) << k for k, b in enumerate(l)) for l in ((7, 8, 16, 20), (9, 13, 19, 22))]
            out.append(('rcp', (*two, len(g) > 1), i))
        elif x & 0x3ff == 0x1c and len(g) == 2 and g[1] == 0x80008400: out.append(('if', None, i))
        elif x & 0x3ff == 0x1c and len(g) == 2 and g[1] == 0x80001bff: out.append(('back', None, i))
        elif x & 0xfff == 0x81c and len(g) == 1: out.append(('else', None, i))
        elif x & 0xfff == 0x41c and len(g) == 1: out.append(('skip', None, i))
        elif x & 0x7fffffff == 0x69c: out.append(('end', None, i))
        elif x & 0x7fffffff == 0xa9c: out.append(('join', None, i))
        else: out.append(('other', ' '.join('%08x' % y for y in g), i))
    return out


def blocks(P):
    """place -> where it goes on, for a test that fails and for the ends of the arms. How far a jump goes stands in it, but is not decoded; three orders of the blocks are known:
    if .. end;  if .. if .. else .. end (iOS's own);  if .. if .. join .. skip .. back: the second arm stands behind, and comes back to the join (capmat)"""
    F = [(k, n) for n, (k, _, _) in enumerate(P) if k in ('if', 'else', 'end', 'skip', 'back', 'join')]; k = [x[0] for x in F]; n = [x[1] for x in F]
    if not k: return {}
    if k == ['if', 'end']: return {n[0]: n[1]}
    if k == ['if', 'if', 'else', 'end']: return {n[0]: n[3], n[1]: n[2] + 1, n[2]: n[3]}
    if k == ['if', 'if', 'join', 'skip', 'back']: return {n[0]: n[4] + 1, n[1]: n[3] + 1, n[3]: n[4] + 1, n[4]: n[2] + 1}
    raise No('blocks %s' % k)


def ready(d, S):
    """a compare in front of the tile's mark that asks the draw's constants alone"""
    return all(d[q][0] == 'K' or d[q][0] == 'S' and d[q][1] in S for q in 'AC')


def run(P, R, S, begin=0, twice=True, rcp='exact'):
    """P: parse(); R: registers {n: bits}; S: shared {n: bits}; from group `begin` on -> registers"""
    R, I, X, pred = dict(R), {}, {}, None; go_on = blocks(P); at = -1
    def read(o):
        if o[0] == 'K':
            i, f32, hi = o[1]
            v = K.get(i)
            if v is None:
                if i != 38: raise No('constant %d' % i)
                v = K38
            return (-abs(v) if o[2] else abs(v)) if o[3] else (-v if o[2] else v)
        bank, n, t, neg, ab = o; w = {'R': R, 'I': I, 'X': X, 'S': S}[bank]
        if n not in w: raise No('%s%d is not written' % (bank, n))
        w = w[n]; v = bf(w) if t == 'f32' else bh(w) if t == 'lo' else bh(w >> 16) if t == 'hi' else (bh(w), bh(w >> 16))
        f = lambda v: -abs(v) if neg and ab else abs(v) if ab else -v if neg else v
        return tuple(map(f, v)) if isinstance(v, tuple) else f(v)
    while at + 1 < len(P):
        at += 1; kind, d, i = P[at]
        if i < begin and not (kind == 'f' and d['op'] == 'cmp' and ready(d, S)) or kind in ('tile', 'other', 'end', 'join'): continue
        if kind in ('else', 'skip', 'back') or kind == 'if' and not pred: at = go_on[at] - 1; continue
        if kind == 'if': continue
        if kind == 'rcp':
            if not d[2] or pred: R[d[0]] = fb(RCP[rcp](bf(R[d[1]])))
            continue
        go = 'ifp' not in d or pred == d['ifp']
        v = {q: read(d[q]) for q in 'ABC' if q in d and q not in d.get('extra', '')}; op = d['op']
        if op == 'cmp': pred = {'lt': v['A'] < v['C'], 'le': v['A'] <= v['C'], 'gt': v['A'] > v['C'], 'ge': v['A'] >= v['C'], 'eq': v['A'] == v['C'], 'ne': v['A'] != v['C']}[d['cond']]
        handed = None
        if d.get('hand') in ('A', 'B', 'C'):
            o = d[d['hand']]; handed = {'R': R, 'I': I, 'S': S, 'X': X}[o[0]][o[1]]
        if op != 'cmp' and go:
            n, t = d['D']; half = t != 'f32'; rnd = h16 if half else lambda x: r32(F(x))
            a, b, c = (v.get(q) for q in 'ABC')
            if t == 'x2' or any(isinstance(x, tuple) for x in (b, c)): raise No('two results')
            if isinstance(a, tuple):
                if op != 'add': raise No('a pair in %s' % op)
                x = rnd(F(rnd(F(a[1]) + F(a[0]))) + F(c)) if twice else rnd(F(a[0]) + F(a[1]) + F(c))
            else:
                x = {'fma': lambda: rnd(F(a) * F(b) + F(c)), 'mul': lambda: fast(a * b, half), 'add': lambda: rnd(F(a) + F(c)), 'mov': lambda: fast(c, half), 'sel': lambda: fast(c if pred else a, half), 'set': lambda: float({'lt': a < c, 'le': a <= c, 'gt': a > c, 'ge': a >= c, 'ne': a != c}[d['cond']] != d['inv']), 'max': lambda: fast(max(a, c), half), 'min': lambda: fast(min(a, c), half)}[op]()
            if d.get('sat'): x = min(max(x, 0.0), 1.0)
            # Without bit 18 a value goes to another place than the next calculation's: an operand of a texture or memory group (five captures of ours read the older value behind such a move)
            if d.get('fwd') == (5, 8): X.pop(n, None)          # one capture (caphome1 m2v_h_luma) looks as if X were that other place [open]: so nothing older may be read there
            to = {} if d.get('fwd') == (5, 8) else I if 'fwd' in d else R; old = to.get(n, 0)
            w = fb(x) if t == 'f32' else old & 0xffff0000 | hb(x) if t == 'lo' else old & 0xffff | hb(x) << 16
            to[n] = w
            if d.get('test'): pred = x > 0; X[n] = w
            if d.get('hand') == 'D': I[d['place']] = w
        if handed is not None: I[d['place']] = handed
    return R


K38 = 0.00010001659393310547                                   # the least alpha a division takes


def unwritten(P, begin=0):
    """registers read before anything wrote them, in order: what the tile, the sampler and the loads filled"""
    w, out = set(), []
    for kind, d, i in P:
        if kind == 'rcp' and i >= begin:
            if (d[1], 'lo') not in w and (d[1], 'f32') not in out: out.append((d[1], 'f32'))
            w |= {(d[0], 'lo'), (d[0], 'hi')}
        if kind != 'f' or i < begin: continue
        for q in 'ABC':
            if q in d and d[q][0] == 'R':
                n, t = d[q][1:3]
                for h in (('lo', 'hi') if t in ('f32', 'x2') else (t,)):
                    if (n, h) not in w and (n, t) not in out: out.append((n, t))
        if 'D' in d and 'fwd' not in d:
            n, t = d['D']; w |= {(n, h) for h in (('lo', 'hi') if t in ('f32', 'x2') else (t,))}
    return out
