"""Reads the float groups of a fragment program field by field and runs them, so that a captured program can be compared with its own shader (spvrun.py).

decode(words) -> dict(op, D, A, B, C, ...) or raises Open with the bits no rule here explains. Nothing is matched against whole captured groups: every bit must be
part of a field. Operand banks: R registers (one file: iterated inputs, temporaries and results), S shared registers, K the constant table, I the value handed on by
the group before, 0 not read. The scheduling bits 23, 41 and 68 are not read by the emulator: it cannot say anything about them."""
import os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import norm
from spvrun import f16, f32, sdiv

IDX = {'A': (6, 12, 20, 19, 29, 28, 46), 'B': (22, 32, 38, 40, 50, 58, 71), 'C': (14, 21, 25, 27, 37, 39, 51), 'D': (4, 16, 24, 33)}
F32 = {'A': 9, 'B': 10, 'C': 26, 'D': 3}
HI = {'A': 81, 'B': 80, 'C': 79, 'D': 72}
NEG = {'A': 47, 'C': 52}; ABS = {'A': 60, 'B': 77, 'C': 70}
SCHED = (23, 41, 64, 65, 66, 67, 68, 69)                        # 67 is the place of a value handed on where bit 54 is clear
COND = {(44, 45, 48, 49): 'lt', (44, 45, 49): 'le', (45, 49): 'gt', (45, 48, 49): 'ge', (45, 48): 'eq', (45,): 'ne'}
# operation bits -> (name, operands read)
OPS = {(): ('fma', 'ABC'), (2, 7): ('mul', 'AB'), (1, 13): ('add', 'AC'), (1, 11, 17): ('mov', 'C'), (1, 7, 13, 62): ('sel', 'AC'), (1, 13, 17, 44, 48, 53): ('max', 'AC'),
       (1, 13, 17, 44, 53): ('min', 'AC'), (1, 2, 7, 13, 17): ('fract', 'A'), (1, 2, 7, 13): ('dy', 'A'), (1, 2, 62): ('dx', 'A')}
# bit 54 clear: the group hands a value on to the next one. Which: bits 73, 76
HAND = {(): 'A', (73,): 'B', (76,): 'C', (73, 76): 'D'}


class Open(Exception): pass


def store(g):
    """per-draw program: the value handed on goes to this shared register (bits 8, 14, 19), None for another group"""
    w = g[0]
    return (w >> 8 & 1) | (w >> 14 & 1) << 1 | (w >> 19 & 1) << 2 if len(g) == 1 and w & ~(1 << 8 | 1 << 14 | 1 << 19) == 0x94e08cb8 else None


def decode(g, ignore=()):
    """one group of the float class; the bits that are left over are named"""
    b = norm.norm(g)
    if b is None: raise Open('length')
    on = {p for p in range(96) if b >> p & 1}
    if 0 not in on or 74 not in on: raise Open('no float group')
    used = {0, 74}; take = lambda *p: used.update(p)
    r = {}
    # --- operation
    cmpb = tuple(sorted(on & {44, 45, 48, 49}))
    if {7, 17, 45} <= on and 13 not in on:
        if cmpb not in COND: raise Open('condition %s' % (cmpb,))
        r['op'], reads = 'cmp', 'AC'; r['cond'] = COND[cmpb]; take(1, 5, 7, 8, 17, *cmpb)
        if not {1, 5, 8} <= on: raise Open('compare without its predicate %s' % sorted({1, 5, 8} - on))
    else:
        fixed = on & {7, 11, 13, 17, 44, 45, 48, 53, 62}
        cand = [(k, v) for k, v in OPS.items() if set(k) - {1, 2} in (fixed, fixed - {11})]     # 11 is also part of A's bank
        if len({n for _, (n, _) in cand}) > 1: cand = [(k, v) for k, v in cand if set(k) - {1, 2} == fixed or 'A' in v[1] and set(k) - {1, 2} == fixed - {11}]
        cand = [(k, v) for k, v in cand if set(k) <= on]
        if len(cand) != 1: raise Open('operation %s' % sorted(fixed))
        (k, (r['op'], reads)), = cand; take(*k)
    # --- the round to an integer below
    if 57 in on: r['floor'] = True; take(57)
    if 75 in on: r['sat'] = True; take(75)
    # --- operands
    def index(x): return sum((p in on) << i for i, p in enumerate(IDX[x]))
    def typ(x): f, h = F32[x] in on, HI[x] in on; return ('f32' if not h else 'x2') if f else ('hi' if h else 'lo')
    def operand(x, bank):
        take(*IDX[x], F32[x], HI[x])
        if bank == 'K': take(*([NEG[x]] if x in NEG else []), 78 if x == 'A' else F32[x]); return ('K', (index(x), F32[x] in on, HI[x] in on), x in NEG and NEG[x] in on)
        neg = x in NEG and NEG[x] in on; ab = ABS[x] in on; take(*([NEG[x]] if x in NEG else []), ABS[x])
        if x == 'A' and typ('A') == 'x2':                         # a pair has a sign for each half
            if neg != (78 in on): raise Open('signs of a pair')
            take(78)
        return (bank, index(x), typ(x), neg, ab)
    if 'A' in reads:
        bank = {(15,): 'R', (15, 30): 'I', (11, 15): 'K', (): 'S'}.get(tuple(sorted(on & {11, 15, 30}))); take(11, 15, 30)
        if bank is None: raise Open('bank of A %s' % sorted(on & {11, 15, 30}))
        r['A'] = operand('A', bank)
    else: take(15, 9)                                             # not read: bank R, f32, register 0
    if 'B' in reads:
        bank = {(43,): 'R', (34, 43): 'I', (1, 43): 'K', (): 'S'}.get(tuple(sorted(on & {1, 34, 43}))); take(1, 34, 43)
        if bank is None: raise Open('bank of B %s' % sorted(on & {1, 34, 43}))
        r['B'] = operand('B', bank)
    else: take(10, 43)
    if 'C' in reads:
        bank = {(35,): 'R', (35, 36): 'I', (2, 35): 'K', (): 'S'}.get(tuple(sorted(on & {2, 35, 36}))); take(2, 35, 36)
        if bank is None: raise Open('bank of C %s' % sorted(on & {2, 35, 36}))
        r['C'] = operand('C', bank)
    else: take(26, 35)
    if 54 in on: take(54)
    else:
        r['hand'] = HAND[tuple(sorted(on & {73, 76}))]; r['place'] = int(67 in on); take(73, 76)
        if r['hand'] in 'ABC' and r['hand'] not in reads: raise Open('hands on an operand it does not read')
    if 59 in on: r['ifp'] = True; take(59)
    # --- destination
    if r['op'] != 'cmp':
        take(*IDX['D'], F32['D'], HI['D']); r['D'] = (index('D'), typ('D'))
        if {5, 8, 18} & on:
            r['fwd'] = tuple(sorted(on & {5, 8, 18})); take(5, 8, 18)
            if 'hand' in r: raise Open('hands on twice')
    else: take(3)
    take(*SCHED, *norm.ENDBITS)
    left = sorted(on - used - set(ignore))
    if left: raise Open('bits %s of %s' % (left, r['op']))
    return r


def _sel(v, t): return v


def halves(x, t, old):
    """a register of which one half was written: the other half is only looked at when something reads it"""
    def at(q):
        def part(h): return x * 0x10001 if h == t else old(h) if callable(old) else old
        if q in ('lo', 'hi'): return part(q)
        return part('lo') & 0xffff | part('hi') & 0xffff0000
    return at


class Machine:
    """registers hold 32-bit patterns; a half lives in the low or high part"""
    def __init__(self, R, S, K): self.R = dict(R); self.S = S; self.K = K; self.I = {}; self.P = None; self.near = None; self.step = None

    def read(self, o):
        if o[0] == 'K':
            v = self.K.get(o[1])
            if v is None: raise Open('constant %s' % (o[1],))
            return -v if o[2] else v
        bank, i, t, neg, ab = o
        if bank == 'S': w = self.S(i)
        elif bank == 'I':
            w = self.I.get(i)
            if w is None: raise Open('nothing was handed on in place %d' % i)
        else:
            if i not in self.R: raise Open('register %d is not written' % i)
            w = self.R[i]
        h = lambda x: struct.unpack('<e', struct.pack('<H', x))[0]
        if callable(w): w = w(t)
        v = struct.unpack('<f', struct.pack('<I', w))[0] if t == 'f32' else h(w & 0xffff) if t == 'lo' else h(w >> 16) if t == 'hi' else (h(w & 0xffff), h(w >> 16))
        for on, f in ((ab, abs), (neg, lambda x: -x)):
            if on: v = tuple(map(f, v)) if isinstance(v, tuple) else f(v)
        return v

    def group(self, r):
        if r.get('ifp') and self.P is False: self.skipped = r; return self.hand(r)
        a, b, c = (self.read(r[x]) if x in r else None for x in 'ABC'); op = r['op']
        if op == 'cmp':
            if a != a or c != c: self.P = None; return self.hand(r)          # not known
            self.P = {'lt': a < c, 'le': a <= c, 'gt': a > c, 'ge': a >= c, 'eq': a == c, 'ne': a != c}[r['cond']]; return self.hand(r)
        import math
        def one(a, b, c):
            if op == 'sel' and self.P is None or r.get('ifp') and self.P is None: return math.nan
            if op != 'sel' and any(x is not None and x != x for x in (a, b, c)): return math.nan
            x = {'fma': lambda: a * b + c, 'mul': lambda: a * b, 'add': lambda: a + c, 'mov': lambda: c, 'sel': lambda: c if self.P else a, 'max': lambda: max(a, c), 'min': lambda: min(a, c), 'fract': lambda: a - math.floor(a), 'dx': lambda: self.d(r, 0), 'dy': lambda: self.d(r, 1)}[op]()
            if r.get('floor'): x = math.floor(x)
            if r.get('sat'): x = min(max(x, 0.0), 1.0)
            return x
        d, t = r['D']; H = lambda x: struct.unpack('<H', struct.pack('<e', f16(x)))[0]
        if t == 'x2':
            two = lambda v, i: v[i] if isinstance(v, tuple) else v
            w = H(one(*(two(v, 0) for v in (a, b, c)))) | H(one(*(two(v, 1) for v in (a, b, c)))) << 16
        else:
            if any(isinstance(v, tuple) for v in (a, b, c)): raise Open('a pair in a single operation')
            x = one(a, b, c)
            if t == 'f32': w = struct.unpack('<I', struct.pack('<f', f32(x)))[0]
            else:
                old = (self.I if 'fwd' in r else self.R).get(d, 0); w = halves(H(x), t, old)
        if 'fwd' in r: self.I[d] = w; return
        if r.get('hand') in ('A', 'B', 'C'): self.hand(r)
        self.R[d] = w
        if r.get('hand') == 'D': self.I[r['place']] = w

    def d(self, r, k):
        """the pixels to the right and below run in step (`near`); each of the three gets the one difference"""
        if self.near is None and self.step is None: raise Open('derivative without neighbours')
        if self.near is not None:
            self.step = f32(self.near[k].read(r['A']) - self.read(r['A']))
            for m in self.near: m.step = self.step
        return self.step

    def hand(self, r):
        """an operand handed on: the register itself, all 32 bits"""
        x = r.get('hand')
        if x is None or x == 'D': return
        o = r[x]
        if o[0] == 'K': raise Open('hands on a constant')
        if o[0] == 'R': self.I[r['place']] = self.R[o[1]]
        elif o[0] == 'S': self.I[r['place']] = self.S(o[1])
        else: self.I[r['place']] = self.I[o[1]]


def unary(m, w):
    """reciprocal, square root and their kin (low byte 1a, 5a, 9a, da): not read yet"""
    raise Open('unary %02x' % (w[0] & 0xff))
