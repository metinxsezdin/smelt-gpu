"""Reads the float groups of a fragment program field by field and runs them, so that a captured program can be compared with its own shader (spvrun.py).

decode(words) -> dict(op, D, A, B, C, ...) or raises Open with the bits no rule here explains. Nothing is matched against whole captured groups: every bit must be
part of a field. Operand banks: R registers (one file: iterated inputs, temporaries and results), S shared registers, K the constant table, V the
attributes (vertex programs only), I the value handed on by the group before. Bank = two bits: A 11, 15; B 1, 43; C 2, 35; 00 S, 01 R, 10 V, 11 K. The scheduling bits 23, 41 and 68 are not read by the emulator: it cannot say anything about them."""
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
# operation bits -> (name, operands it works on). Every group has all three operands; one that is not worked on is the constant 0, or is fetched only to be handed on
OPS = {(): ('fma', 'ABC'), (7,): ('mul', 'AB'), (13,): ('add', 'AC'), (17,): ('mov', 'C'), (7, 13, 62): ('sel', 'AC'), (13, 17, 44, 48, 53): ('max', 'AC'),
       (13, 17, 44, 53): ('min', 'AC'), (7, 13, 17): ('fract', 'A'), (7, 13): ('dy', 'A'), (62,): ('dx', 'A')}
BANK = {'A': (11, 15, 30), 'B': (1, 43, 34), 'C': (2, 35, 36)}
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
    if 0 not in on: raise Open('no float group')
    used = {0, 74}; take = lambda *p: used.update(p)
    r = {}
    # --- only if the predicate holds (59, 74) or does not hold (59 alone)
    if 59 in on: r['ifp'] = 74 in on; take(59)
    elif 74 not in on: raise Open('bit 74 clear without a predicate')
    # --- operation
    cmpb = tuple(sorted(on & {44, 45, 48, 49}))
    if {7, 17, 45} <= on and not on & {13, 53, 62}:
        if cmpb not in COND: raise Open('condition %s' % (cmpb,))
        r['op'], reads = 'cmp', 'AC'; r['cond'] = COND[cmpb]; take(3, 5, 7, 8, 17, *cmpb)
        if not {5, 8} <= on: raise Open('compare without its predicate %s' % sorted({5, 8} - on))
    else:
        k = tuple(sorted(on & {7, 13, 17, 44, 48, 49, 53, 61, 62}))                            # 45 is the result register's here, below
        if k == (17, 49): raise Open('operation (17, 49): a move with a test, by live programs alone')
        if k not in OPS: raise Open('operation %s' % (k,))
        r['op'], reads = OPS[k]; take(*k)
    if 57 in on: r['floor'] = True; take(57)
    if 75 in on: r['sat'] = True; take(75)
    # --- operands
    def index(x): return sum((p in on) << i for i, p in enumerate(IDX[x]))
    def typ(x): f, h = F32[x] in on, HI[x] in on; return ('f32' if not h else 'x2') if f else ('hi' if h else 'lo')
    for x in 'ABC':
        b0, b1, i = BANK[x]; take(b0, b1, i, *IDX[x], F32[x], HI[x], ABS[x]); neg = x in NEG and NEG[x] in on; ab = ABS[x] in on
        if x in NEG: take(NEG[x])
        bank = {(0, 0): 'S', (0, 1): 'R', (1, 0): 'V', (1, 1): 'K'}[int(b0 in on), int(b1 in on)]
        if i in on:
            if bank != 'R': raise Open('bank of %s handed on' % x)
            bank = 'I'
        if x == 'A' and r['op'] != 'cmp' and typ('D') == 'x2':    # two halves are made: A has a sign for each, whatever A itself is
            take(78)
            if neg != (78 in on): r['signs'] = (neg, 78 in on); neg = True
        elif x == 'A' and typ('A') == 'x2':
            if neg != (78 in on): raise Open('signs of a pair')
            take(78)
        o = ('K', (index(x), F32[x] in on, HI[x] in on), neg, ab) if bank == 'K' else (bank, index(x), typ(x), neg, ab)
        if x in reads: r[x] = o
        elif o != ('K', (0, True, False), False, False): r[x] = o; r['extra'] = r.get('extra', '') + x
    # --- a value handed on beside the result
    if 54 in on: take(54)
    else:
        r['hand'] = HAND[tuple(sorted(on & {73, 76}))]; r['place'] = int(67 in on); take(73, 76)
        if r['hand'] != 'D' and r['hand'] not in r: raise Open('hands on constant 0')
    if 'extra' in r and set(r['extra']) != {r.get('hand')}: raise Open('operand %s is neither worked on nor handed on' % r['extra'])
    # --- destination
    if r['op'] != 'cmp':
        take(*IDX['D'], 42, 45, F32['D'], HI['D']); r['D'] = (index('D') + 16 * (42 in on) + 32 * (45 in on), typ('D'))
        # bits 42 and 45: the 16 and the 32 of the register (captures of ours: 8 registers from 16 to 29, 21 from 32 to 52, nearly all read later under that number)
        if {5, 8, 18} & on:
            r['fwd'] = tuple(sorted(on & {5, 8, 18})); take(5, 8, 18)
            if on & {42, 45}: raise Open('bits 42, 45 with a value handed on')
            if 'hand' in r: raise Open('hands on twice')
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
            v = abs(v) if o[3] else v; return -v if o[2] else v
        bank, i, t, neg, ab = o
        if bank == 'S': w = self.S(i)
        elif bank == 'I':
            w = self.I.get(i)
            if w is None: raise Open('nothing was handed on in place %d' % i)
        elif bank == 'V': raise Open('attributes are not run here')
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
        if 'ifp' in r and self.P is not None and self.P != r['ifp']: self.skipped = r; return self.hand(r)
        op = r['op']
        if self.P is None and (op == 'sel' or 'ifp' in r):         # which operand, or whether at all, is not known yet: nothing is read
            if op != 'cmp': self.put(r, lambda t: 0x7fc00000 if t == 'f32' else 0x7e007e00)
            return
        if self.moves_bits(r): return
        a, b, c = (self.read(r[x]) if x in r and x not in r.get('extra', '') else None for x in 'ABC')
        if 'signs' in r and a is not None:                          # read with both signs: the half that has none gets its own back
            a = a if isinstance(a, tuple) else (a, a); a = tuple(v if n else -v for v, n in zip(a, r['signs']))
        if op == 'cmp':
            if a != a or c != c: self.P = None; return self.hand(r)          # not known
            self.P = {'lt': a < c, 'le': a <= c, 'gt': a > c, 'ge': a >= c, 'eq': a == c, 'ne': a != c}[r['cond']]; return self.hand(r)
        import math
        def one(a, b, c):
            if op == 'sel' and self.P is None or 'ifp' in r and self.P is None: return math.nan
            if op != 'sel' and any(x is not None and x != x for x in (a, b, c)): return math.nan
            if r.get('floor') and c is not None and c == c and abs(c) != math.inf: c = math.floor(c)      # of operand C, behind its sign: f_at_floor, r9f_077, r9f_149, r9s_039
            x = {'fma': lambda: a * b + c, 'mul': lambda: a * b, 'add': lambda: a + c, 'mov': lambda: c, 'sel': lambda: c if self.P else a, 'max': lambda: max(a, c), 'min': lambda: min(a, c), 'fract': lambda: a - math.floor(a), 'dx': lambda: self.d(r, 0), 'dy': lambda: self.d(r, 1)}[op]()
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
        self.put(r, w)

    def put(self, r, w):
        d = r['D'][0]
        if r.get('fwd') == (5, 8): self.I.pop(d, None); return    # without bit 18 it does not reach the place the next calculation reads (6 captures of ours, the read in the very next group): whoever reads there is refused
        if 'fwd' in r: self.I[d] = w; return
        if r.get('hand') in ('A', 'B', 'C'): self.hand(r)
        self.R[d] = w
        if r.get('hand') == 'D': self.I[r['place']] = w

    def moves_bits(self, r):
        """a move or a selection of whole registers keeps all 32 bits, whatever they hold"""
        x = {'mov': 'C', 'sel': None if self.P is None else 'C' if self.P else 'A'}.get(r['op'])
        if x is None or r['D'][1] != 'f32' or r.get('sat') or r.get('floor') or 'ifp' in r and self.P is None: return False
        o = r[x]
        if o[0] == 'K' or o[2] != 'f32' or o[3] or o[4]: return False
        w = self.S(o[1]) if o[0] == 'S' else self.I.get(o[1]) if o[0] == 'I' else self.R[o[1]]
        self.put(r, w)
        return True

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
