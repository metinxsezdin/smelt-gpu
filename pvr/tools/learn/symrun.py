#!/usr/bin/env python3
"""Reads two fragment programs as expressions and says whether they compute the same, every rounding included (2026-12-24). For programs that cannot be compared word for word, because registers,
order and the constants' places differ. It runs no numbers: `matrun.py` does.
What it takes for equal, and nothing else: operands of a sum, a product, a maximum or a minimum exchanged; a sign moved through a sum or product (rounding is symmetric); an operation on 0 or 1
that is a copy; a half that is rounded to half again; registers and constants in other places, one place for one place through the whole program.
A reciprocal or inverse root is a name with its operand: bit 17 tells them apart (ours: every one of 36 groups in shaders with inversesqrt and nothing else, none in shaders with divisions alone).
What bit 18 and those above 21 but 24 and 28 do is not known: they are part of the name, so programs that differ in them are different. Its second word: 80000220 as in matrun; bit 1 the 16 of the source [reading].
A group it does not read is an error, not a difference.
WHAT IT CANNOT SEE: that a constant is read from a wrong place, if nothing else uses that place. `equal` gives the map of places: whoever asks must hold it against what lies there."""
import inspect, os, sys
sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')]
import matrun as m

No = m.No
WAITS = {10, 11, 12, 14, 15, 21, 24, 28, 31}                    # of a unary group: scheduling. 21, 24 and 28 differ among four equal operations of one shader (learn1 frcp_*, frsqrt_*, fsqrt_*)


# What a program finds in its registers: the tile's colours, texels, constants. A constant may be a half in one program and the same number as f32 in the other (the vendor's per-draw program
# unpacks it): so a place is a register with the part read of it, and any may stand for any, one for one.
GIVEN = ('in', 's')


class Fork(Exception): pass


def parse(words):
    """matrun.parse, with the unary groups' whole name"""
    G = m.groups(words); end = G.index(m.END); out = []
    for i, g in enumerate(G[:end]):
        if not m.isf(g) and g[0] & 0x7f == 0x1a and len(g) <= 2:
            x = g[0]; two = [sum((x >> b & 1) << k for k, b in enumerate(l)) for l in ((7, 8, 16, 20), (9, 13, 19, 22))]; held = False
            if len(g) == 2:
                y = g[1] & 0x7fffffff
                if y & ~0x222 or not y & 0x200: raise No('a unary group with %08x' % g[1])
                held = bool(y & 0x20); two[1] += 16 * (y >> 1 & 1)
            name = tuple(b for b in range(7, 31) if x >> b & 1 and b not in WAITS | {7, 8, 16, 20, 9, 13, 19, 22}); out.append(('un', (two[0], two[1], held, name), i))
        elif g[0] & 0xff == 0x4e and len(g) == 4: out.append(('load', load(g), i))
        elif g[0] & 0x7f == 0x3e and (len(g) == 2 or g[2:] == (0x0d8c0100, 0x8004003c)): out.append(('tex', texel(g), i))
        elif len(g) == 3 and g[0] & 0x8f == 0 and (x := pick(g)): out.append(('pick', x, i))        # others of the class: not read, below
        else: out += [(k, d, i) for k, d, _ in m.parse(list(g) + list(m.END))]
    return out


def load(g):
    """what a load of uniforms fills: (first register, halves). Register: 4 times the low bits of word 2, bit 30 of word 1 is 2, bit 29 is 1; size: bits 21 to 25 of word 2, 1 a byte (0 halves here), then
    1, 2, 4, 8 halves [reading: the 9 loads of 89802d and the 6 of 3f294e fill just the registers those read and nobody writes]. Which bytes it takes does not stand in it: word 1 has the number of an address."""
    if g[2] >> 28 or g[2] & 0x380 != 0x380 or g[1] & 0x7ff != 0x21e: raise No('a load %s' % ' '.join('%08x' % x for x in g))
    size = {1: 0, 2: 1, 4: 2, 8: 4, 16: 8}.get(g[2] >> 21 & 31)
    if size is None: raise No('a load of size %d' % (g[2] >> 21 & 31))
    return 4 * (g[2] & 0x3f) + 2 * (g[1] >> 30 & 1) + (g[1] >> 29 & 1), size


PICK = (0x0690fd20, 0x0152a13a, 0x040c0a18)
def field(g, bits): return sum((g[p // 32] >> p % 32 & 1) << k for k, p in enumerate(bits))
TEX_XY, TEX_TO, PICK_RAW, PICK_TO = (34, 16, 18, 33, 48, 61), (32, 22, 26, 36, 49, 58), (42, 61, 57, 74, 69, 22), (19, 41, 53, 59, 70, 46)
def without(g, bits):
    w = list(g)
    for p in bits: w[p // 32] &= ~(1 << p % 32)
    return tuple(w)


def texel(g):
    """(first of the coordinate's two registers, first result register, halves, the other bits). Readings, from the live 8b2161, which reads 13 texels: with these bits every register of the coordinates
    is one that was written for it, and each of the 52 channels is where the choice (`pick`) behind it finds it; halves (bit 35): 838 of 841 texels of ours, the three others move a pair whole.
    Groups of four words only with the last two of the live program: others (one stands behind the tile's mark in 89802d) are not read.
    The other bits hold the texture, the sampler, the level and the waits: whoever compares must hold them against each other."""
    return field(g, TEX_XY), field(g, TEX_TO), g[1] >> 3 & 1, without(g, TEX_XY + TEX_TO + (35,))


def pick(g):
    """a choice by a flag of the draw between a decoded texel, handed on in I0 or I1, and the raw one in a register: iOS's module has 52 (OpSelect), the live 8b2161 52 such groups.
    -> (place of the decoded one, register of the raw one, result: register or place, handed on). Readings: the raw one's six bits are the only ones that fit the 52; the result's: the only choice of six
    bits with which no value is lost or written over unread. The flag is read from one of two places (bits 29 and 39, one of them set); its value is not looked at: 1 is taken for decoded.
    None: another group of this class"""
    if without(g, PICK_RAW + PICK_TO + (4, 9, 43, 29, 39, 89, 6, 16, 17, 18, 94, 95)) != PICK: return None
    on = field(g, (4, 9, 43))
    if field(g, (29, 39)) not in (1, 2) or on not in (0, 7): return None
    return field(g, (89,)), field(g, PICK_RAW), field(g, PICK_TO), bool(on)


def ishalf(x):
    """its value is a half's: made as one, read from one, or picked from such"""
    return x[0] in ('k', 'h') or x[0] in ('s', 'in', 'part') and x[2] != 'f32' or x[0] in ('neg', 'abs', 'sat') and ishalf(x[1]) or x[0] in ('max', 'min') and all(map(ishalf, x[1])) or x[0] == 'ite' and ishalf(x[2]) and ishalf(x[3])


ZERO, ONE = ('k', 0), ('k', 1)
def neg(x): return x[1] if x[0] == 'neg' else x if x == ZERO else ('neg', x)
def bare(x): return (x[1], True) if x[0] == 'neg' else (x, False)
def absolute(x): x = bare(x)[0]; return x if x[0] in ('abs', 'sat', 'k') else ('abs', x)
def rnd(t, x): return ('f' if t == 'f32' else 'h', x)
def conv(t, x):
    if t == 'f32' or ishalf(x): return x
    x, n = bare(x); x = ('h', x); return neg(x) if n else x
def terms(t, l, more=()):
    """a sum rounded once: l: products (a, b), more: single terms. Each term carries its sign; the sum's own sign stays free: `same` tries both"""
    T = []
    for a, b in l:
        (a, na), (b, nb) = bare(a), bare(b)
        if ZERO in (a, b): continue
        if ONE in (a, b): x = b if a == ONE else a; more = (*more, neg(x) if na != nb else x); continue
        T.append((('*', (a, b)), na != nb))
    T += [bare(x) for x in more if x != ZERO]
    if not T: return ZERO
    if len(T) == 1: x, n = T[0]; x = rnd(t, x) if x[0] == '*' else conv(t, x); return neg(x) if n else x
    return rnd(t, ('+', tuple(T)))


def run(P, sure, twice=False, last=None, names=None, picks=None):
    """-> (the four halves it ends with, the way taken); sure: {condition: True or False}; an unknown one at a jump: Fork. last: [(bank, number, part)], those values instead of the four halves.
    names: {group: (number, a dict)}: the value that calculation makes gets a name, a place of that number, and its expression is put into the dict: to compare it once, however often it is used.
    picks: the draw's flag, if it is known: True: decoded texels; False: the texels as they are"""
    R, I, X, way = {}, {}, {}, []; go_on = m.blocks(P); pred = None; at = -1
    def reg(w, bank, n):
        if n not in w:
            if bank != 'R': raise No('%s%d is not written' % (bank, n))
            w[n] = ('f', ('in', n, 'f32'))
        return w[n]
    def value(v, t):
        if t == 'x2': return (value(v, 'lo'), value(v, 'hi'))
        if v[0] == 'f' and t != 'f32' and v[1][0] == 'bits':                                 # a register moved whole carries its two halves
            if v[1][1 if t == 'lo' else 2] is None: raise No('a half nobody wrote')
            return v[1][1 if t == 'lo' else 2]
        if v[0] == 'f': return v[1] if t == 'f32' else ('in', v[1][1], t) if v[1][0] == 'in' and v[1][2] == 'f32' else ('part', v[1], t)
        if t == 'f32': return ('bits', v[1], v[2])
        x = v[1 if t == 'lo' else 2]
        if x is None: raise No('a half nobody wrote')
        return x
    def read(o):
        if o[0] == 'K': x, ng, ab = ('k', o[1][0]), o[2], o[3]
        else:
            bank, n, t, ng, ab = o
            x = ((('s', n, 'lo'), ('s', n, 'hi')) if t == 'x2' else ('s', n, t)) if bank == 'S' else value(reg({'R': R, 'I': I, 'X': X}[bank], bank, n), t)
        def f(v): v = absolute(v) if ab else v; return neg(v) if ng else v
        return tuple(map(f, x)) if isinstance(x[0], tuple) else f(x)
    def ite(p, a, b): return a if a == b else (a if sure[p] else b) if p in sure else ('ite', p, a, b)
    pair = lambda x: x is not None and isinstance(x[0], tuple)
    while at + 1 < len(P):
        at += 1; kind, d, i = P[at]
        if kind in ('tile', 'end', 'join'): continue
        if kind == 'fill':                                      # a register, or (register, the number it goes by as a place): where another place had its number before
            n, x = d if isinstance(d, tuple) else (d, d); R[n] = ('f', ('in', x, 'f32')); continue
        if kind == 'load':
            n, size = d
            for k in range(max(1, size // 2)):
                x = ('in', 1000 + 10 * i + k, 'f32')
                if size == 0: R[n] = ('f', x); continue               # a byte, as a whole number
                if size == 1: was = reg(R, 'R', n); R[n] = ('2', ('in', x[1], 'lo'), value(was, 'hi') if was[0] == 'f' else was[2])
                else: R[n + k] = ('f', x)
            continue
        if kind == 'given':                                     # a load's result: (register, part), a place of its own. Which it is, whoever asks must know and say
            n, t = d; x = ('in', 1000 + 10 * i, t)
            if isinstance(n, str): I[int(n[1:])] = ('f', x); continue               # 'I1': a value handed on
            was = reg(R, 'R', n); keep = [value(was, 'lo'), value(was, 'hi')] if was[0] == 'f' else [was[1], was[2]]
            if t == 'f32': R[n] = ('f', x)
            else: keep[t == 'hi'] = x; R[n] = ('2', *keep)
            continue
        if kind == 'tex':
            xy, to, half, rest = d
            if half: raise No('a texel in halves')
            c = tuple(value(reg(R, 'R', xy + k), 'f32') for k in (0, 1))
            for k in range(4): R[to + k] = ('f', ('tex', k, *c))
            continue
        if kind == 'pick':
            ready, raw, to, on = d; x = ('f', ('pick', value(reg(I, 'I', ready), 'f32'), value(reg(R, 'R', raw), 'f32')))
            if picks is not None: x = ('f', x[1][1 if picks else 2])
            if on: I[to] = x
            else: R[to] = x
            continue
        if kind == 'other': raise No('group %d is not read: %s' % (i, d))
        if kind == 'if':
            if pred is None: raise No('a jump without a condition')
            p, pos = pred
            if p not in sure: raise Fork(p)
            if (p, sure[p]) not in way: way.append((p, sure[p]))
            if sure[p] != pos: at = go_on[at] - 1
            continue
        if kind in ('else', 'skip', 'back'): at = go_on[at] - 1; continue
        if kind == 'un':
            to, of, held, name = d; x = ('u', name, value(reg(R, 'R', of), 'f32'))
            if held: was = value(reg(R, 'R', to), 'f32'); x = ite(pred[0], x, was) if pred[1] else ite(pred[0], was, x)
            R[to] = ('f', x); continue
        op = d['op']; a, b, c = (read(d[q]) if q in d and q not in d.get('extra', '') else None for q in 'ABC'); handed = None
        if d.get('hand') in ('A', 'B', 'C'):
            o = d[d['hand']]; handed = (('f', ('s', o[1], 'f32')) if o[2] == 'f32' else ('2', ('s', o[1], 'lo'), ('s', o[1], 'hi'))) if o[0] == 'S' else reg({'R': R, 'I': I, 'X': X}[o[0]], o[0], o[1])
        if d.get('signs') or d.get('floor') or d.get('test') and op != 'mov': raise No('a form of %s' % op)
        if op == 'cmp':
            if pair(a) or pair(c): raise No('a pair compared')
            q = d['cond']
            if q in ('lt', 'le'): a, c, q = c, a, {'lt': 'gt', 'le': 'ge'}[q]
            pred = (('cmp', 'eq', a, c), q == 'eq') if q in ('eq', 'ne') else (('cmp', q, a, c), True)
        else:
            n, t = d['D']; half = 'f32' if t == 'f32' else 'h'
            def one(a, b, c):
                if op == 'fma': x = terms(half, [(a, b)], (c,))
                elif op == 'mul': x = terms(half, [(a, b)])
                elif op == 'add': x = terms(half, [], (a, c))
                elif op == 'mov': x = conv(half, c)
                elif op == 'sel':
                    if pred is None: raise No('a choice without a condition')
                    x = conv(half, ite(pred[0], *((c, a) if pred[1] else (a, c))))
                elif op in ('max', 'min'): x = conv(half, (op, (a, c)))
                elif op == 'set':
                    q = d['cond']; u, v, one_, zero = (a, c, ZERO, ONE) if d['inv'] else (a, c, ONE, ZERO)
                    if q in ('lt', 'le'): u, v, q = v, u, {'lt': 'gt', 'le': 'ge'}[q]
                    x = ite(('cmp', 'eq', u, v), zero, one_) if q == 'ne' else ite(('cmp', q, u, v), one_, zero)
                elif op in ('dx', 'dy', 'fract'): x = rnd(half, (op, a))
                else: raise No('operation %s' % op)
                return x if not d.get('sat') or x[0] == 'sat' or x in (ZERO, ONE) else ('sat', x)
            def guard(new, old):
                if 'ifp' not in d: return new
                p, pos = pred; return ite(p, new, old()) if d['ifp'] == pos else ite(p, old(), new)
            if d.get('fwd') == (5, 8): X.pop(n, None)                                         # what X held is not to be trusted then, see matrun
            to = {} if d.get('fwd') == (5, 8) else I if 'fwd' in d else R                     # (5, 8): no calculation reads it, see matrun
            was = reg(R, 'R', n) if to is R and 'ifp' in d else to.get(n)
            if t == 'x2':
                pick = lambda x, k: x[k] if pair(x) else x
                new = ('2', *(guard(one(*(pick(x, k) for x in (a, b, c))), lambda k=k: value(was, ('lo', 'hi')[k])) for k in (0, 1)))
            else:
                if any(map(pair, (a, b, c))):
                    # Two halves into one: both products and the third; a pair and a third. In one rounding, or in two (`twice`).
                    if op == 'fma' and pair(a) and pair(b) and not pair(c): x = terms(half, [(a[0], b[0]), (a[1], b[1])], (c,))
                    elif op == 'add' and pair(a) and not pair(c): x = terms(half, [], (terms(half, [], a), c)) if twice else terms(half, [], (*a, c))
                    else: raise No('a pair in %s' % op)
                    if d.get('sat'): x = ('sat', x)
                else: x = one(a, b, c)
                x = guard(x, lambda: value(was, t))
                if t == 'f32': new = ('f', x)
                else:
                    keep = [None, None] if was is None else [value(was, 'lo'), value(was, 'hi')] if was[0] == 'f' else [was[1], was[2]]
                    keep[t == 'hi'] = x; new = ('2', *keep)
            if handed is not None: I[d['place']] = handed; handed = None
            if names and i in names: names[i][1][names[i][0]] = value(new, t); new = ('f', ('in', names[i][0], 'f32')) if t == 'f32' else new
            to[n] = new
            if d.get('test'): pred = (('cmp', 'gt', value(new, t), ZERO), True); X[n] = new
            if d.get('hand') == 'D': I[d['place']] = new
        if handed is not None: I[d['place']] = handed
    def out(n, t):
        try: return value(R[n], t) if n in R else ('in', n, t)
        except No: return ('nobody', n, t)
    if last: return [value({'R': R, 'I': I, 'X': X}[b][n], t) for b, n, t in last], way
    return [out(0, 'lo'), out(0, 'hi'), out(1, 'lo'), out(1, 'hi')], way


def ways(P, twice=False, sure=None):
    """every way through the program: [(conditions, the four halves it ends with)]"""
    sure = dict(sure or {})
    try: o, w = run(P, sure, twice); return [(dict(w), o)]
    except Fork as f: p = f.args[0]; return ways(P, twice, {**sure, p: True}) + ways(P, twice, {**sure, p: False})


def same(x, y, M):
    """yields every map ({place here: place there}, and back) that extends M and makes x and y the same"""
    if x[0] == 'neg' and x[1][0] in 'fh' and y[0] in 'fh' and x[1][1][0] == y[1][0] == '+': yield from rounded(x[1], y, M, True); return
    if y[0] == 'neg' and y[1][0] in 'fh' and x[0] in 'fh' and y[1][1][0] == x[1][0] == '+': yield from rounded(x, y[1], M, True); return
    k = x[0]
    if k in GIVEN and y[0] in GIVEN:
        if x in M[0]:
            if M[0][x] == y: yield M
        elif y not in M[1] and free(x, M[0]) and free(y, M[1]): yield {**M[0], x: y}, {**M[1], y: x}
        return
    if k != y[0] or len(x) != len(y): return
    if k == 'k':
        if x == y: yield M
    elif k in 'fh' and x[1][0] == y[1][0] == '+': yield from rounded(x, y, M, False)
    elif k in ('*', 'max', 'min'): yield from perm(x[1], y[1], M, same)
    elif k == 'cmp' and x[1] == 'eq':
        if y[1] == 'eq': yield from perm(x[2:], y[2:], M, same)
    else: yield from every(x[1:], y[1:], M)


def free(x, m):
    """a register is one number or two halves, not both"""
    return all((*x[:2], t) not in m for t in (('lo', 'hi') if x[2] == 'f32' else ('f32',)))


def rounded(x, y, M, flip):
    if x[0] == y[0]: yield from perm(x[1][1], y[1][1], M, lambda p, q, M: same(p[0], q[0], M) if (p[1] != q[1]) == flip else iter(()))


def every(a, b, M):
    if not a: yield M; return
    p, q = a[0], b[0]
    if isinstance(p, tuple) and p and isinstance(p[0], str) and isinstance(q, tuple) and q and isinstance(q[0], str): it = same(p, q, M)
    else: it = iter((M,) if p == q else ())
    for N in it: yield from every(a[1:], b[1:], N)


def perm(a, b, M, f):
    if len(a) != len(b): return
    if not a: yield M; return
    for i in range(len(b)):
        for N in f(a[0], b[i], M): yield from perm(a[1:], b[:i] + b[i + 1:], N, f)


def equal(P, Q, twice=(False, True), most=200000):
    """(True, the places) or (False, why): for each way of P one of Q with the same conditions and results, one map of places for all; however pairs are summed"""
    left = [most]
    def pay(p, q, M):
        left[0] -= 1
        if left[0] < 0: raise No('too many orders to try')
        yield from same(p, q, M)
    for t in twice:
        A, B = ways(P, t), ways(Q, t)
        if len(A) != len(B): return False, '%d ways and %d' % (len(A), len(B))
        def one(p, q, M):
            if len(p[0]) != len(q[0]): return
            for N in perm(tuple(p[0].items()), tuple(q[0].items()), M, lambda x, y, M: pay(x[0], y[0], M) if x[1] == y[1] else iter(())): yield from every(tuple(p[1]), tuple(q[1]), N)
        r = next(perm(tuple(A), tuple(B), ({}, {}), one), None)
        if r is None: return False, 'nothing makes them the same (a pair summed in %s)' % ('two roundings' if t else 'one')
    return True, r[0]


def behind_the_tile(P, colours=()):
    """a program from the tile's mark on, with every load and the compares of constants alone in front of it. What is cut off: how the texel's place and its texels come about, and the tile's colours;
    their registers are places given from outside. colours: the registers that the reads behind the mark fill, whatever a load had put there before."""
    b = next(i for k, _, i in P if k == 'tile'); every = set(range(256))
    P = [x for x in P if x[0] == 'load' or x[0] not in ('other', 'tex', 'pick') and (x[2] > b or x[0] == 'f' and x[1]['op'] == 'cmp' and m.ready(x[1], every))]
    k = next((k for k, x in enumerate(P) if x[2] > b), len(P)); return P[:k] + [('fill', n, b) for n in colours] + P[k:]


def work(P):
    """how many calculations a program (or a piece of one) has: an equality of two empty pieces says nothing"""
    return sum(k == 'un' or k == 'f' for k, _, _ in P)


def show(x, deep=9):
    if deep == 0: return '..'
    s = lambda y: show(y, deep - 1); k = x[0]
    if k == 'k': return {0: '0', 1: '1', 38: 'k38', 40: '2', 42: '.5'}.get(x[1], 'k%d' % x[1])
    if k == 'in' and x[1] >= 1000: return 'L%d+%d%s' % ((x[1] - 1000) // 10, x[1] % 10, {'f32': '', 'lo': 'l', 'hi': 'h'}[x[2]])
    if k in GIVEN: return '%s%d%s' % ({'in': 'R', 's': 'S'}[k], x[1], {'f32': '', 'lo': 'l', 'hi': 'h'}[x[2]])
    if k == '+': return ' '.join(('-' if n else '+') + s(v) for v, n in x[1])
    if k == '*': return s(x[1][0]) + '*' + s(x[1][1])
    if k in ('max', 'min'): return '%s(%s, %s)' % (k, s(x[1][0]), s(x[1][1]))
    if k == 'cmp': return '%s %s %s' % (s(x[2]), {'gt': '>', 'ge': '>=', 'eq': '=='}[x[1]], s(x[3]))
    if k == 'u': return '%s%s(%s)' % ('rsq' if 17 in x[1] else 'rcp', ''.join('.%d' % b for b in x[1] if b != 17), s(x[2]))
    return '%s(%s)' % ({'f': '', 'neg': '-'}.get(k, k), ', '.join(s(y) if isinstance(y, tuple) else str(y) for y in x[1:]))
