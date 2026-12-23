"""Reads a captured vertex program field by field and runs it against its own GLSL on random inputs (fdec.py's fields, spvrun.py's interpreter of the shader).

python3 vdec.py DIR/NAME.va.ta3d=SHADER.vert... or: vdec.py learn3 [REGEX]      (needs PVRSP, and GLSLC for the shader's SPIR-V)
What differs from fragment groups: a third operand bank V, the registers the fetch fills (R0 up), which results go to as well; an output group moves one register to one
output. Destination of a group: bits 5 and 8 and 18: the place D of a value handed on; bit 5 alone (23 set): register D of V; none: the one temporary T, which an output
group reads when its bit 14 is clear. Bits 23, 41, 64-69: scheduling, not looked at. Any other bit is an error by name, so `equal` means every bit was read."""
import collections, inspect, os, random, re, struct, subprocess, sys, tempfile      # inspect before pvr/tools, which has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..')]
import fdec, norm, spvrun
import frag_fields as FF
from fdec import IDX, F32, HI, NEG, ABS, Open

P = os.environ.get('PVRSP', ''); PDS, USC, STREAM = 0xda00000000, 0xe000000000, 0xeb00002000
BANK = {'A': ((11, 15, 30), {(15,): 'T', (15, 30): 'I', (11, 15): 'K', (): 'S', (11,): 'V'}), 'B': ((1, 34, 43), {(43,): 'T', (34, 43): 'I', (1, 43): 'K', (): 'S', (1,): 'V'}),
        'C': ((2, 35, 36), {(35,): 'T', (35, 36): 'I', (2, 35): 'K', (): 'S', (2,): 'V'})}
SCHED = (23, 41, 64, 65, 66, 67, 68, 69)
# (13, 17, 44, 48, 49) is the maximum a compare and a select became (v9_rc_swap); how it differs from the other at a NaN is not known.
# what is left after banks, operands, destination and scheduling -> operation
OPS = {(): 'fma', (7,): 'mul', (13,): 'add', (7, 13, 62): 'sel', (13, 17, 44, 48, 53): 'max', (13, 17, 44, 53): 'min', (13, 17, 44, 48, 49): 'max', (17,): 'mov'}


def out_group(w):
    """one word, low seven bits 3a: output, bank, register"""
    if w & 0x7f != 0x3a: return None
    d = (w >> 7 & 1) | (w >> 8 & 3) << 1 | (w >> 19 & 1) << 3 | (w >> 28 & 1) << 4; r = (w >> 12 & 3) | (w >> 15 & 1) << 2 | (w >> 26 & 1) << 3 | (w >> 29 & 1) << 4
    return d, ('S' if not w >> 18 & 1 else 'V' if w >> 14 & 1 else 'T'), r


def decode(g):
    b = norm.norm(g)
    if b is None: raise Open('length %d' % len(g))
    on = {p for p in range(96) if b >> p & 1}
    if 0 not in on or 74 not in on: raise Open('no float group')
    bank, used = {}, {0, 74}
    for x, (bits, names) in BANK.items():
        k = tuple(sorted(on & set(bits)))
        if k not in names: raise Open('bank of %s %s' % (x, k))
        bank[x] = names[k]; used |= set(bits)
    r = {}
    if {7, 17, 45} <= on and 13 not in on:
        c = tuple(sorted(on & {44, 45, 48, 49}))
        if c not in fdec.COND: raise Open('condition %s' % (c,))
        r['op'], r['cond'], reads = 'cmp', fdec.COND[c], 'AC'; used |= {5, 7, 8, 17, 23, *c}
    else:
        k = tuple(sorted(on & {7, 13, 17, 44, 45, 48, 49, 53, 57, 62})); c = tuple(sorted(set(k) & {44, 45, 48, 49}))
        # A result that is also held against zero for the select behind it: learn9 v9_rc_deg (eq)
        if k not in OPS and 45 in c and c in fdec.COND: r['test'] = fdec.COND[c]; used |= set(c); k = tuple(x for x in k if x not in c)
        if k not in OPS: raise Open('operation %s' % (k,))
        r['op'] = OPS[k]; used |= set(k); reads = {'fma': 'ABC', 'mul': 'AB', 'mov': 'C'}.get(r['op'], 'AC')
    idx = lambda x: sum((p in on) << i for i, p in enumerate(IDX[x]))
    for x in 'ABC':
        used |= set(IDX[x]) | {F32[x], HI[x]}
        neg = NEG.get(x) in on; ab = ABS[x] in on; used |= {NEG.get(x, 0), ABS[x]}
        f, h = F32[x] in on, HI[x] in on
        if x not in reads:
            if idx(x) or neg or ab or bank[x] != 'K' and not (r['op'] == 'cmp'): raise Open('%s is not read by %s but set' % (x, r['op']))
            continue
        # A half of a register: bit f32 clear. In a register with f32 set the high bit belongs to nothing known.
        if bank[x] == 'K': r[x] = ('K', (idx(x), f, h), neg)
        else:
            t = 'f32' if f and not h else 'x2' if f else 'hi' if h else 'lo'
            r[x] = (bank[x], idx(x), t, neg, ab)
    if 54 not in on:
        # the value of an operand, or the result, is handed on too, as in fragments: bits 73 and 76 say which, 67 the place
        r['hand'] = fdec.HAND[tuple(sorted(on & {73, 76}))]; r['place'] = int(67 in on); used |= {73, 76}
        if r['hand'] in 'ABC' and r['hand'] not in reads: raise Open('hands on an operand it does not read')
    used |= {54, 3, 5, 8, 18, *IDX['D'], *SCHED, *norm.ENDBITS}
    if r['op'] != 'cmp':
        if 3 not in on: raise Open('a half result')
        k = tuple(sorted(on & {5, 8, 18})); d = idx('D')
        r['D'] = {(5, 8, 18): ('I', d), (5,): ('V', d), (): ('T', d), (5, 8): ('', 0) if 'test' in r else None}.get(k)      # 5 and 8: no result, as in a compare
        if r['D'] is None: raise Open('destination %s' % (k,))
    if 'hand' in r and r.get('D', ('',))[0] == 'I': raise Open('hands on twice')
    left = sorted(on - used)
    if left: raise Open('bits %s of %s' % (left, r['op']))
    return r


class Machine(fdec.Machine):
    def __init__(self, V, S, K): super().__init__({}, S, K); self.V = dict(V); self.T = {}

    def read(self, o):
        if o[0] in ('V', 'T'):
            self.R = self.V if o[0] == 'V' else self.T
            return super().read(('R',) + tuple(o[1:]))
        return super().read(o)

    def group(self, r):
        a, b, c = (self.read(r[x]) if x in r else None for x in 'ABC'); op = r['op']
        if op == 'cmp':
            self.P = {'lt': a < c, 'le': a <= c, 'gt': a > c, 'ge': a >= c, 'eq': a == c, 'ne': a != c}[r['cond']]
            if 'hand' in r: self.I[r['place']] = self.raw(r[r['hand']])
            return
        if op == 'sel' and self.P is None: raise Open('select before a compare')
        # One rounding for a group (assumed; the comparison is within a few last bits)
        x = {'fma': lambda: a * b + c, 'mul': lambda: a * b, 'add': lambda: a + c, 'mov': lambda: c, 'sel': lambda: c if self.P else a, 'max': lambda: max(a, c), 'min': lambda: min(a, c)}[op]()
        x = spvrun.f32(x); bank, d = r['D']; bits = struct.unpack('<I', struct.pack('<f', x))[0]
        if 'test' in r: self.P = {'lt': x < 0, 'le': x <= 0, 'gt': x > 0, 'ge': x >= 0, 'eq': x == 0, 'ne': x != 0}[r['test']]
        # An operand is read before the result can take its register
        kept = None if r.get('hand') in (None, 'D') else self.raw(r[r['hand']])
        if bank: {'I': self.I, 'V': self.V, 'T': self.T}[bank][d] = bits
        if 'hand' in r: self.I[r['place']] = bits if kept is None else kept

    def raw(self, o):
        if o[0] == 'K': raise Open('hands on a constant')
        return self.S(o[1]) if o[0] == 'S' else {'I': self.I, 'V': self.V, 'T': self.T}[o[0]][o[1]]


def words(B, a, n):
    """n words from a on, zeros where the dump ends"""
    for va, x in B:
        if va <= a < va + len(x): d = x[a - va:a - va + 4 * n]; return list(struct.unpack('<%dI' % (len(d) // 4), d)) + [0] * (n - len(d) // 4)
    raise Open('no memory at %#x' % a)


def program(B):
    """(USC groups, {register: byte of the record}, {shared register: ('u', address) or value})"""
    s = words(B, STREAM, 64); i = next(k for k in range(60) if s[k] >> 24 == 8 and s[k] & 0xff0000 and s[k + 1] & 0xffff00ff == 0x04020000)
    code = words(B, PDS + ((s[i + 2] & 0xffffff) << 4), 16); d = [0] * 4 + words(B, PDS + s[i + 4], 40); fetch = {}; base = None
    for x in code:
        if x >> 28 == 0xf:
            if x & 7 == 1: raise Open('the vertex number')
            if x >> 26 & 1: usc = USC + (d[2 * (x >> 3 & 0x7f)] << 2); break
            continue
        a, c = 2 * (x >> 7 & 15), 2 * (x & 15); at = d[a] | d[a + 1] << 32; q = 2 * (d[c + 1] >> 1); b = d[q] | d[q + 1] << 32; base = b if base is None else min(base, b)
        for k in range(d[c] & 0xfff): fetch[(d[c] >> 13 & 0xfff) + k] = at + 4 * k
    w = words(B, usc, 512); w = w[:w.index(0x8000031c)]; g, cur = [], []
    for x in w:
        cur.append(x)
        if x >> 31: g.append(cur); cur = []
    shared = {}
    if s[0] == 0x08000000 and s[1] == 0x04800000:
        c = words(B, PDS + (s[2] << 4), 8); d = words(B, PDS + s[4], 32)
        for x in c:
            if x >> 28 != 0xf: break
            if x & 7 == 2: raise Open('a program per draw')
            a, k = 2 * (x >> 3 & 0x7f), (x >> 10 & 0xff) // 2; at = d[a] | d[a + 1] << 32
            for j in range(d[k] & 0xfff): shared[(d[k] >> 13 & 0xfff) + j] = at + 4 * j
            if x >> 26 & 1: break
    # A second binding (inst=) starts inside the first one's record
    return g, {r: a - base for r, a in fetch.items()}, shared


LAY = {'pos': (0, 4, 'f'), 'q': (16, 4, 'f'), 'c': (32, 4, 'h')}      # captri6 vcomp=4 a2=1 a3=1


def spirv(src):
    # What the interpreter has not: a matrix times a vector. Stated as its sum, for the reference only.
    src = re.sub(r'u\.m \* (pos|vec4\((?:[^()]|\([^()]*\))*\))', lambda m: '(u.m[0] * %s.x + u.m[1] * %s.y + u.m[2] * %s.z + u.m[3] * %s.w)' % ((m.group(1),) * 4), src)
    d = tempfile.mkdtemp(); p = d + '/a.vert'; open(p, 'w').write(src)
    subprocess.run([os.environ['GLSLC'], '--target-env=vulkan1.1', p, '-o', d + '/a.spv'], check=True); m = spvrun.Module(d + '/a.spv')
    for v in m.var: m.dec.setdefault(v, {})                       # the block with gl_Position has no decoration of its own
    return m


_K = None
def table():
    global _K
    if _K is None:
        import femu; _K = femu.constants()
    return _K


def compare(path, src, n=24):
    """'equal', or why not"""
    B = FF.load_dump(path)
    g, fetch, shared = program(B); mod = spirv(src)
    dec = [(out_group(x[0]) if len(x) == 1 else None) or decode(x) for x in g]
    w = words(B, 0x8000020c00, 40); ub = [w[i] | 0x80 << 32 for i in range(len(w) - 2) if w[i + 1] == 0x80 and w[i + 2] in (0x40, 0x60, 0x100)]
    where = dict(zip((3, 4), ub)); rnd = random.Random(7); worst = 0
    for _ in range(n):
        rec = {a: [spvrun.f32(rnd.uniform(-1.5, 1.5)) if k == 'f' else spvrun.f16(rnd.uniform(-1.5, 1.5)) for _ in range(m)] for a, (_, m, k) in LAY.items()}
        raw = struct.pack('<8f4e', *rec['pos'], *rec['q'], *rec['c']); env = spvrun.Env(rnd); env.input = lambda loc, c, r=rec: r[('pos', 'q', 'c')[loc]][c]
        V = {r: struct.unpack('<I', raw[o:o + 4])[0] for r, o in fetch.items()}
        def S(i):
            a = shared.get(i)
            if a is None: raise Open('shared register %d is not filled' % i)
            for b, base in where.items():
                if base <= a < base + 0x100: return struct.unpack('<I', env.uniform(b, a - base, 4))[0]
            return words(B, a, 1)[0]
        env.uniform(3, 0, 4); env.uniform(4, 0, 4); m = Machine(V, S, table()); got = {}
        for r in dec:
            if isinstance(r, tuple): d, bank, i = r; got[d] = {'S': S, 'V': m.V.get, 'T': m.T.get}[bank](i) if bank != 'S' else S(i)
            else: m.group(r)
        want = spvrun.run(mod, env); locs = sorted(k for k in want if k != 'builtin'); w = want['builtin'][0] + [x for k in locs for x in want[k]]
        for k, x in enumerate(w):
            if got.get(k) is None: raise Open('output %d is not written' % k)
            y = struct.unpack('<f', struct.pack('<I', got[k]))[0]; e = abs(x - y) / max(1e-3, abs(x))
            if not e < 1e-4: return 'MISREAD output %d: %r, the shader %r' % (k, y, x)
            worst = max(worst, e)
    return 'equal'


def main():
    c = collections.Counter(); jobs = []
    for a in sys.argv[1:]:
        if '=' in a: p, s = a.split('=', 1); jobs.append((os.path.basename(p)[:-9], p, open(s).read()))
        elif a.startswith('learn'):
            import json
            for s in json.load(open('%s/%s/spec.json' % (P, a))):
                if s['kind'] == 'p' and s.get('vert'): jobs.append((a + ' ' + s['name'], '%s/%s/out/%s.va.ta3d' % (P, a, s['name']), s['vert']))
    for n, p, s in jobs:
        try: v = compare(p, s)
        except (Open, spvrun.Unknown) as e: v = 'open: %s' % e
        except (KeyError, IndexError, TypeError, StopIteration) as e: v = 'reader: %r' % e
        c[v.split(':')[0].split(' ')[0]] += 1; print('%-24s %s' % (n, v))
    print(dict(c))


if __name__ == '__main__': main()
