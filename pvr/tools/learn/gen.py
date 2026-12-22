"""Shader generator of the learn loop: templates (one new operation each) x operand rows, own synthetic GLSL only.
The shell is alu_gen.py's: r_k = v[b+32k], v[b+32N+32k] = o_k, o_k = r_k except o_m = the expression, so the store fixes
the destination register and the unchanged outputs name the source registers.

choose() is the "next batch" step: it looks at what the current model cannot decide (fit.py) and picks the rows that
settle most of it. Reasons are recorded per shader (spec 'why'):
  new op        no capture of this operation yet: rows until every register bit of every operand takes both values and no
                two of them are equal or complementary over the rows, + 2 held-out rows
  new form      operation known, a type / modifier / operand kind of it is not: 3 rows
  pair          a 1-bit setting without a pair of captures that differs only there
  weight        a register weight (8, 16) not seen set in that slot
  constant      constants per slot; the same constant in several slots tests the common operand code
  position      control groups / multi-group operations: captured in several shapes, solved by position"""
import json, os, random, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
sys.modules.pop('dis', None)      # pvr/tools/dis.py has the name of a stdlib module that the import above loaded
from collections import Counter
from itertools import combinations
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, '..'))
import alu_gen as AG  # noqa: E402  F, U, tool, ops (opcode check) of the batch-4 generator
F, U = AG.F, AG.U
HDR = '#version 450\n%slayout(local_size_x=32) in;\nlayout(std430,binding=0) buffer B{uint v[];};\nvoid main(){'
X16 = ('#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require\n#extension GL_EXT_shader_explicit_arithmetic_types_int16 : require\n'
       '#extension GL_EXT_shader_16bit_storage : require\n')
hl = lambda i, j: (max(i, j), min(i, j))
H = lambda i, h: 'h%d.%s' % (i, 'xy'[h])
T16 = ('lo', 'hi')


def shell(s):
    N = s['n']; b = 'uint b=gl_LocalInvocationIndex;' + ''.join('uint r%d=v[b+%du];' % (k, 32 * k) for k in range(N))
    o = ['r%d' % k for k in range(N)]
    if s.get('f16'): b += ''.join('f16vec2 h%d=unpackFloat2x16(r%d);' % (i, i) for i in sorted(set(s['srcs'])))
    for k, e in s['out'].items(): o[int(k)] = e
    b += s.get('pre', '')
    return HDR % ((X16 if s.get('f16') else '') + '#extension GL_EXT_control_flow_attributes : enable\n' * ('[[' in s.get('post', ''))) + b + ''.join('v[b+%du]=%s;' % (32 * (N + k), o[k]) for k in range(N)) + s.get('post', '') + '}\n'


# ------------------------------------------------------------------ templates: name -> (target, nsrc, build(m, srcs) -> fields)
TMPL = {}
def tmpl(name, target, nsrc, build, new=False, rows=None, **kw):
    """rows = training rows; a new operation needs enough of them to separate all register bits of its operands"""
    if rows is None: rows = {1: 4, 2: 5}.get(nsrc, 6) if new else 2
    TMPL[name] = dict(name=name, target=target, nsrc=nsrc, build=build, new=new, rows=rows, **kw)


def one(expr, labels, need, **kw): return dict(expr=expr, labels=labels, need=need, **kw)


def commut(op, glsl, need, t=None):
    """a op b on f32 registers"""
    def b(m, q):
        i, j = q; h, l = hl(i, j); return one(U(glsl % (F(i), F(j))), [(op, {'A': h, 'B' if op == 'mul' else 'C': l}, {}, m)], need)
    return b


# target 1: f32 arithmetic (more registers, chains on computed values)
tmpl('add', 1, 2, commut('add', '%s+%s', ['OpFAdd'])); tmpl('mul', 1, 2, commut('mul', '%s*%s', ['OpFMul']))
tmpl('fma', 1, 3, lambda m, q: one(U('fma(%s,%s,%s)' % tuple(map(F, q))), [('fma', dict(A=max(q[:2]), B=min(q[:2]), C=q[2]), {}, m)], ['Fma']))
tmpl('min', 1, 2, commut('min', 'min(%s,%s)', ['FMin'])); tmpl('max', 1, 2, commut('max', 'max(%s,%s)', ['FMax']))
tmpl('mov_sat', 1, 1, lambda m, q: one(U('clamp(%s,0.0,1.0)' % F(q[0])), [('mov', dict(C=q[0]), {'sat': 1}, m)], ['FClamp']))
for op, g, need in (('mul', '%s*%s', 'OpFMul'), ('add', '%s+%s', 'OpFAdd')):
    def satb(m, q, op=op, g=g, need=need):
        h, l = hl(*q); return one(U('clamp(%s,0.0,1.0)' % (g % (F(q[0]), F(q[1])))), [(op, {'A': h, 'B' if op == 'mul' else 'C': l}, {'sat': 1}, m)], [need, 'FClamp'])
    tmpl(op + '_sat', 1, 2, satb, pair='sat')
tmpl('fma_sat', 1, 3, lambda m, q: one(U('clamp(fma(%s,%s,%s),0.0,1.0)' % tuple(map(F, q))), [('fma', dict(A=max(q[:2]), B=min(q[:2]), C=q[2]), {'sat': 1}, m)], ['Fma', 'FClamp']), pair='sat')
tmpl('fma_negc', 1, 3, lambda m, q: one(U('fma(%s,%s,-%s)' % tuple(map(F, q))), [('fma', dict(A=max(q[:2]), B=min(q[:2]), C=q[2]), {'negC': 1}, m)], ['Fma', 'OpFNegate']), rows=2)
tmpl('mul_absa', 1, 2, lambda m, q: one(U('abs(%s)*%s' % (F(max(q)), F(min(q)))), [('mul', dict(A=max(q), B=min(q)), {'absA': 1}, m)], ['OpFMul', 'FAbs']), rows=2)
tmpl('mul_absb', 1, 2, lambda m, q: one(U('%s*abs(%s)' % (F(max(q)), F(min(q)))), [('mul', dict(A=max(q), B=min(q)), {'absB': 1}, m)], ['OpFMul', 'FAbs']))
for r in ('ceil', 'trunc', 'roundEven', 'floor'):
    tmpl(r, 1, 1, lambda m, q, r=r: one(U('%s(%s)' % (r, F(q[0]))), [('mov', dict(C=q[0]), {'round': r}, m)], [r[0].upper() + r[1:]]), rows=3 if r != 'floor' else 1)
tmpl('chain_mm', 1, 3, lambda m, q: one(U('%s*%s*%s' % tuple(map(F, q))), None, ['OpFMul']), new=True, rows=3)
tmpl('chain_am', 1, 3, lambda m, q: one(U('(%s+%s)*%s' % tuple(map(F, q))), None, ['OpFAdd', 'OpFMul']), new=True, rows=3)
tmpl('chain_ma', 1, 3, lambda m, q: one(U('min(%s*%s,%s)' % tuple(map(F, q))), None, ['OpFMul', 'FMin']), new=True, rows=3)
for n in (2, 3, 4):
    def dotb(m, q, n=n):
        v = lambda a: 'vec%d(%s)' % (n, ','.join(F(x) for x in a)); return one(U('dot(%s,%s)' % (v(q[:n]), v(q[n:]))), None, ['OpDot'])
    tmpl('dot%d' % n, 1, 2 * n, dotb, new=True, rows=2 if n < 4 else 1, n=16)


# target 2: f16 arithmetic and f16 <-> f32
def h2(op, g):
    """packed: both halves of the result; the second pair reads its operands with the halves crossed when x"""
    def b(m, q, x=0):
        i, j = q[:2]; h, l = hl(i, j); s = 'B' if op == 'mul' else 'C'; out, lab = [], []
        for d in (0, 1):
            a = [(i, d), (j, d ^ x)] + ([(q[2], d)] if len(q) > 2 else [])
            out.append(g % tuple(H(*y) for y in a)); ty = {k: T16[e] for k, e in a}
            sl = dict(A=h, C=q[2], B=l) if len(q) > 2 else {'A': h, s: l}
            lab.append((op, sl, dict({'t' + y: ty[k] for y, k in sl.items()}, tD=T16[d]), m))
        return one('packFloat2x16(f16vec2(%s,%s))' % tuple(out), lab, [], f16=1)
    return b
for op, g, k in (('add', '%s+%s', 2), ('mul', '%s*%s', 2), ('fma', 'fma(%s,%s,%s)', 3), ('min', 'min(%s,%s)', 2), ('max', 'max(%s,%s)', 2)):
    tmpl('h_' + op, 2, k, h2(op, g), rows=2); tmpl('hx_' + op, 2, k, lambda m, q, b=h2(op, g): b(m, q, 1), rows=1)
for d in (0, 1):
    tmpl('h2f_' + T16[d], 2, 1, lambda m, q, d=d: one(U('float(%s)' % H(q[0], d)), [('mov', dict(C=q[0]), dict(tC=T16[d]), m)], ['OpFConvert'], f16=1), rows=3)
    for op, g, s, need in (('mul', '%s*%s', 'B', 'OpFMul'), ('add', '%s+%s', 'C', 'OpFAdd')):
        def mix(m, q, d=d, op=op, g=g, s=s, need=need):
            h, l = hl(*q); sl = {'A': h, s: l}; return one(U(g % ('float(%s)' % H(q[0], d), F(q[1]))), [(op, sl, {'t' + ('A' if q[0] == h else s): T16[d]}, m)], [need, 'OpFConvert'], f16=1)
        tmpl('hmix_%s_%s' % (op, T16[d]), 2, 2, mix, rows=2)
tmpl('f2h', 2, 2, lambda m, q: one('packFloat2x16(f16vec2(float16_t(%s),float16_t(%s)))' % (F(q[0]), F(q[1])),
     [('mov', dict(C=q[0]), dict(tD='lo'), m), ('mov', dict(C=q[1]), dict(tD='hi'), m)], ['OpFConvert'], f16=1), rows=4)

# target 3: compare and select
COND = dict(lt='<', le='<=', gt='>', ge='>=', eq='==', ne='!=')
for c in COND:
    tmpl('sel_' + c, 3, 4, lambda m, q, c=c: one('(%s%s%s)?r%d:r%d' % (F(q[0]), COND[c], F(q[1]), q[2], q[3]),
         [('cmp', dict(A=q[0], C=q[1]), {'cond': c}, None), ('sel', dict(A=q[3], C=q[2]), {}, m)], ['OpSelect']), rows=3 if c == 'lt' else 1)
for k in (0.0, 0.5, 1.0, 2.0):
    tmpl('selk_c%g' % k, 3, 3, lambda m, q, k=k: one('(%s<%r)?r%d:r%d' % (F(q[0]), k, q[1], q[2]),
         [('cmp', dict(A=q[0], C='K:%g' % k), {'cond': 'lt'}, None), ('sel', dict(A=q[2], C=q[1]), {}, m)], ['OpSelect']), rows=2)
tmpl('sel_kt', 3, 3, lambda m, q: one(U('mix(%s,0.5,%s<%s)' % (F(q[2]), F(q[0]), F(q[1]))), [('cmp', dict(A=q[0], C=q[1]), {'cond': 'lt'}, None), ('sel', dict(A=q[2], C='K:0.5'), {}, m)], ['OpSelect']), rows=2)
tmpl('sel_kf', 3, 3, lambda m, q: one(U('mix(0.5,%s,%s<%s)' % (F(q[2]), F(q[0]), F(q[1]))), [('cmp', dict(A=q[0], C=q[1]), {'cond': 'lt'}, None), ('sel', dict(A='K:0.5', C=q[2]), {}, m)], ['OpSelect']), rows=2)
tmpl('hsel', 3, 4, lambda m, q: one('(%s<%s)?r%d:r%d' % (H(q[0], 0), H(q[1], 1), q[2], q[3]),
     [('cmp', dict(A=q[0], C=q[1]), dict(cond='lt', tA='lo', tC='hi'), None), ('sel', dict(A=q[3], C=q[2]), {}, m)], ['OpSelect'], f16=1), rows=3)
for c in ('lt', 'eq'):
    for t, w in (('u', 'r%d'), ('i', 'int(r%d)')):
        if t + c == 'ieq': continue
        tmpl('%ssel_%s' % (t, c), 3, 4, lambda m, q, c=c, w=w: one('(%s%s%s)?r%d:r%d' % (w % q[0], COND[c], w % q[1], q[2], q[3]), None, ['OpSelect']), new=True, rows=6 if t + c == 'ult' else 2)

# target 4: conversions (u8 / u16 / u32 <-> float), the "unsupported intrinsic" of the census
for n, e, need in (('u2f', 'float(r%d)', 'OpConvertUToF'), ('i2f', 'float(int(r%d))', 'OpConvertSToF')):
    tmpl(n, 4, 1, lambda m, q, n=n, e=e, need=need: one(U(e % q[0]), [(n, dict(A=q[0]), {}, m)], [need]), new=True)
for n, e, need in (('f2u', 'uint(%s)', 'OpConvertFToU'), ('f2i', 'uint(int(%s))', 'OpConvertFToS')):
    tmpl(n, 4, 1, lambda m, q, n=n, e=e, need=need: one(e % F(q[0]), [(n, dict(A=q[0]), {}, m)], [need]), new=True)
for k in range(4): tmpl('u8f_%d' % k, 4, 1, lambda m, q, k=k: one(U('float((r%d>>%du)&255u)' % (q[0], 8 * k)), None, ['OpConvertUToF'], attrs={'byte': 'b%d' % k}), new=True, rows=2, fam='u8f')
for k in range(2): tmpl('u16f_%d' % k, 4, 1, lambda m, q, k=k: one(U('float((r%d>>%du)&65535u)' % (q[0], 16 * k)), None, ['OpConvertUToF'], attrs={'half': T16[k]}), new=True, rows=2, fam='u16f')
tmpl('un8f', 4, 1, lambda m, q: one(U('unpackUnorm4x8(r%d).y' % q[0]), None, ['UnpackUnorm4x8']), new=True, rows=3)

# target 5: sqrt / rsqrt / reciprocal / divide
for n, e, need in (('sqrt', 'sqrt(%s)', 'Sqrt'), ('rsqrt', 'inversesqrt(%s)', 'InverseSqrt'), ('rcp', '1.0/%s', 'OpFDiv')):
    tmpl(n, 5, 1, lambda m, q, e=e, need=need: one(U(e % F(q[0])), None, [need]), new=True)
tmpl('div', 5, 2, lambda m, q: one(U('%s/%s' % (F(q[0]), F(q[1]))), None, ['OpFDiv']), new=True, rows=6)

# target 6: integer logic for vertex ids and 8/16-bit values
for n, e, need in (('iand', 'r%d&r%d', 'OpBitwiseAnd'), ('ior', 'r%d|r%d', 'OpBitwiseOr'), ('ishl', 'r%d<<(r%d&31u)', 'OpShiftLeftLogical')):
    tmpl(n, 6, 2, lambda m, q, e=e, need=need: one(e % tuple(q), None, [need]), new=True, rows=5 if n == 'iand' else 3)
for k in (1, 2, 255, 65535):
    tmpl('iandk_%d' % k, 6, 1, lambda m, q, k=k: one('r%d&%du' % (q[0], k), None, ['OpBitwiseAnd'], attrs={'k': str(k)}), new=True, rows=2, fam='iandk')


# ------------------------------------------------------------------ rows
def rows(t, rnd, wide):
    """random operand rows; m = 1 is avoided: the vendor renames registers there (FLOW-NOTES 1)"""
    k = t['nsrc']; n = t.get('n') or (wide or 8)
    if k > n - 1: n = 16
    while True:
        m = rnd.choice([x for x in range(n) if x != 1]); q = rnd.sample([x for x in range(n) if x != m], k)
        yield n, m, q


def columns(L, nb=3):
    """register-bit columns over the rows L = [(m, srcs)]"""
    c = {}
    for v in range(1 + len(L[0][1])):
        for b in range(nb): c[(v, b)] = tuple((([m] + q)[v] >> b) & 1 for m, q in L)
    return c


def confounds(L):
    c = list(columns(L).values()); inv = lambda x: tuple(1 - y for y in x)
    return sum(len(set(x)) == 1 for x in c) * 3 + sum(x == y or x == inv(y) for x, y in combinations(c, 2))


def make(t, n, m, q, held, why, tag=''):
    d = t['build'](m, q); f = t.get('fam') or t['name']
    nm = '%s_%s' % (t['name'], '_'.join(map(str, [m] + q))) + tag
    v = dict(D=m); v.update(zip('ABC', q[:3])); v.update({'s%d' % i: x for i, x in enumerate(q[3:])})
    return dict(name=nm.replace('.', 'p'), kind='c', tmpl=t['name'], fam=f, n=n, m=m, srcs=q, out={m: d['expr']}, labels=d['labels'], need=d['need'], f16=d.get('f16', 0),
                vars=v, attrs=d.get('attrs', {}), held=held, why=why, target=t['target'])


def choose(undecided, solved, weights, done=(), seed=7):
    """-> list of shader specs. undecided(spec) -> list of what the current model cannot say about the op groups of a
    labelled spec ([] = fully predicted); solved: positional families with nothing open; weights: register weights
    {(slot, bit)} already seen set; done: specs already captured, never written again (their rows count for the
    separation of a new operation's operands). A template with nothing open gets no training rows, only one held-out check."""
    rnd = random.Random(seed); S, used = [], {x['name'] for x in done}; empty = set()
    old = {}
    for x in done:
        if x['kind'] == 'c' and x['m'] is not None and x.get('tmpl'): old.setdefault(x['tmpl'], []).append((x['m'], x['srcs']))
    def push(x):
        if x['name'] not in used: used.add(x['name']); S.append(x)
    cnt = Counter()
    for t in TMPL.values():
        fam = t.get('fam') or t['name']; R = []; lab0 = t['build'](*next(rows(t, rnd, None))[1:])['labels']
        if fam in solved: continue
        cap = t['rows']; open_ = None; prev = old.get(t['name'], [])
        known = t['new'] and lab0 and not undecided(make(t, *next(rows(t, rnd, None)), False, ''))
        if known:                                                # a labelled new operation that is predicted now: one check
            push(make(t, *next(rows(t, rnd, None)), True, 'held out')); continue
        while len(R) < cap:
            best = None
            for i in range(60):
                n, m, q = next(rows(t, rnd, None if t['new'] or i % 3 else 16))
                if any(m == a and q == b for _, a, b in R) or (m, q) in prev: continue
                if t['new']: k = confounds(prev + [(a, b) for _, a, b in R] + [(m, q)])
                else:
                    x = make(t, n, m, q, False, ''); u = undecided(x)
                    w = {(y, s) for _, sl, _, d in x['labels'] for y, r in list(sl.items()) + [('D', d)] if isinstance(r, int) for s in range(3, r.bit_length()) if r >> s & 1}
                    k = -5 * bool(u) - sum(((y not in weights) * 3 + 1) / (1 + cnt[y]) for y in w) + (n > 8) * 0.5
                    if best is None or k < best[0]: open_ = u
                if best is None or k < best[0]: best = (k, n, m, q)
            _, n, m, q = best
            if not t['new'] and not open_ and not t.get('pair'):   # nothing to learn here: one check row and on
                push(make(t, n, m, q, True, 'held out')); break
            R.append((n, m, q)); x = make(t, n, m, q, False, 'new op' if t['new'] else 'open: ' + ', '.join(open_ or [t.get('pair', '')])[:90]); push(x)
            for _, sl, _, d in x['labels'] or []:
                cnt.update((y, s) for y, r in list(sl.items()) + [('D', d)] if isinstance(r, int) for s in range(3, r.bit_length()) if r >> s & 1)
        if t.get('pair') and R:                                  # the same row without the modifier: one-difference pair
            n, m, q = R[0]; push(make(TMPL[t['name'].split('_')[0]], n, m, q, False, 'pair ' + t['pair']))
        if t['new'] and cap >= 4:                                # held out: predicted by `take` before it is used
            n, m, q = next(rows(t, rnd, None)); push(make(t, n, m, q, True, 'held out'))
    for a, b in (('mul_absa', 'mul'), ('fma_negc', 'fma')):
        for x in [y for y in S if y['fam'] == a and not y['held']][:1]: push(make(TMPL[b], x['n'], x['m'], x['srcs'], False, 'pair'))
    for x in wide_rows(rnd) + const_shells() + branches() + loads16():
        if x['labels'] and not x.get('multi') and not undecided(x) or x['fam'] in solved: continue
        if x['name'] in used: empty.add(x['fam'])
        push(x)
    return controls() + S, sorted(empty - {x['fam'] for x in S})


def wide_rows(rnd):
    """registers 16-23: 24-element shell"""
    out = []
    for t, m, q in (('add', 18, [21, 5]), ('add', 4, [23, 17]), ('mul', 22, [20, 19]), ('mul', 9, [17, 6]), ('fma', 20, [23, 18, 16]), ('fma', 16, [21, 3, 22])):
        out.append(make(TMPL[t], 24, m, q, False, 'weight 16'))
    return out


KSETS = [[2.0, 0.5, 0.25, 0.125, 0.75, 3.0, 4.0, 1.5], [10.0, 0.1, 0.3, 0.2, 1 / 3, 0.6, 8.0, 16.0], [0.0625, 5.0, 6.0, 1 / 255, 255.0, 32.0, 0.375, 0.9]]


def const_shells():
    """eight constants per shader, one per output k: o_k = r_k op K_k. Groups are matched by the decoded destination."""
    out = []
    for n in range(len(KSETS)):
        for op in ('mul', 'add', 'fmab', 'fmac', 'max'):
            ks = KSETS[n]
            o, lab = {}, []
            if op == 'max' and n == 2: ks = [0.0, 1.0] + ks[2:]            # 0 and 1 fold away in mul / add
            for k, K in enumerate(ks):
                c = 'K:%g' % K; r = F(k); j = (k + 3) % 8; h, l = hl(k, j); lit = repr(K)
                if op == 'mul': e = '%s*%s' % (r, lit); g = ('mul', dict(A=c, B=k))
                elif op == 'add': e = '%s+%s' % (r, lit); g = ('add', dict(A=c, C=k))
                elif op == 'max': e = 'max(%s,%s)' % (r, lit); g = ('max', dict(A=c, C=k))
                elif op == 'fmab': e = 'fma(%s,%s,%s)' % (r, lit, F(j)); g = ('fma', dict(A=c, B=k, C=j))
                else: e = 'fma(%s,%s,%s)' % (r, F(j), lit); g = ('fma', dict(A=h, B=l, C=c))
                # outputs of fma forms read r_j, which another output overwrites: write them to the upper half of a 16 shell
                d = k if op in ('mul', 'add', 'max') else k + 8
                o[d] = U(e); lab.append((g[0], g[1], {}, d))
            out.append(dict(name='k_%s_%d' % (op, n), kind='c', fam='k_' + op, n=8 if op in ('mul', 'add', 'max') else 16, m=None, srcs=[], out=o, labels=lab, multi=1,
                            need=[], f16=0, vars={}, attrs={}, held=False, why='constant', target=6))
    return out


def branches():
    """if with a then-body of L stores and an else-body of E stores: real jumps from L = 8 on (FLOW-NOTES 4.3)"""
    out = []
    for L, E in ((8, 0), (9, 0), (10, 0), (12, 0), (14, 0), (16, 0), (8, 4), (10, 4), (12, 8)):
        body = lambda n, a: ''.join('v[b+%du]=r%d*r%d+%du;' % (512 + 32 * i, (i + a) % 8, (i + a + 3) % 8, 1001 + i) for i in range(n))
        post = '[[dont_flatten]] if(%s<%s){%s}' % (F(0), F(1), body(L, 0)) + ('else{%s}' % body(E, 1) if E else '')
        out.append(dict(name='br_%d_%d' % (L, E), kind='c', fam='br', n=8, m=None, srcs=[], out={}, post=post, labels=None, need=['OpBranchConditional'], f16=0,
                        vars=dict(L=L, E=E), attrs={}, held=(L, E) == (12, 0), why='position', target=7))
    return out


def loads16():
    """direct 16-bit storage buffer loads (float16_t / uint16_t arrays) at four element offsets"""
    out = []
    for t, conv in (('float16_t', 'floatBitsToUint(float(%s))'), ('uint16_t', 'uint(%s)')):
        for i, off in enumerate((0, 1, 2, 5)):
            src = ('#version 450\n' + X16 + 'layout(local_size_x=32) in;\nlayout(std430,binding=0) buffer B{%s v[];};\nvoid main(){uint b=gl_LocalInvocationIndex;' % t
                   + 'v[2u*b+512u]=v[2u*b+%du];}\n' % off)
            out.append(dict(name='ld16_%s_%d' % ('f' if t[0] == 'f' else 'u', off), kind='c', fam='ld16_' + t[0], n=1, m=None, srcs=[], out={}, src=src, labels=None,
                            need=[], f16=1, vars=dict(off=off), attrs={}, held=False, why='position', target=8))
    return out


def controls():
    """repeats of old captures: `take` refuses the batch if their op groups changed"""
    out = []
    base = dict(name='ctl_base', kind='c', fam='ctl', n=8, m=None, srcs=[], out={}, labels=None, need=[], f16=0, vars={}, attrs={}, held=False, why='control base', target=0)
    out.append(base)
    for old, t, m, q in (('fadd_457', 'add', 4, [5, 7]), ('fmul_320', 'mul', 3, [2, 0]), ('fma_0532', 'fma', 0, [5, 3, 2])):
        x = make(TMPL[t], 8, m, q, False, 'control ' + old, '_ctl'); x['old'] = old; out.append(x)
    out.append(dict(base, name='ctl_iadd', m=6, srcs=[2, 3], out={6: 'r2+r3'}, vars=dict(D=6, A=2, B=3), old='iadd_623', why='control iadd_623', need=['OpIAdd']))
    return out


# ------------------------------------------------------------------ fragment shaders (captri): what compute cannot teach
def fragments():
    """half / ushort uniforms per DMA slot, derivatives and 0x1a-family ops with all four lanes live"""
    sys.path.insert(0, os.path.join(HERE, '..', '..', 'sh'))
    import gencapintr3 as G3
    out = []
    def add(name, fam, body, v, args='', decl='', held=False):
        out.append(dict(name=name, kind='g', fam=fam, frag=G3.FH + '#extension GL_EXT_shader_explicit_arithmetic_types_int16 : require\n' * ('uint16' in decl) + decl
                        + 'void main() {\n  o = %s;\n}\n' % body, args=args, vars=v, attrs={}, held=held, why='position', target=9))
    for t, ty in (('h', 'float16_t'), ('us', 'uint16_t')):
        for w in range(4):
            for hi in (0, 1):
                fl = [x for x in range(4) if x != w]
                decl = G3.ubo(sorted([(4 * w + 2 * hi, ty, 'h')] + [(4 * x, 'float', 'f%d' % x) for x in fl]))
                conv = 'float(u.h)' if t == 'h' else 'float(uint(u.h))/65535.0'
                add('%s_w%d%s' % (t, w, 'lh'[hi]), 'u_' + t, 'vec4(%s, %s)' % (conv, ', '.join('u.f%d' % x for x in fl)), dict(W=w, H=hi),
                    'ubo=1 need16=1', decl, held=(w, hi) == (2, 1))
    P = [(0, 1, 2, 3), (1, 3, 0, 2), (3, 0, 1, 2), (2, 3, 1, 0), (0, 2, 3, 1)]
    for op, e, var, n in (('fwidth', 'fwidth(%s)', 'l', 5), ('dfdx', 'dFdx(%s)', 'l', 4), ('dfdy', 'dFdy(%s)', 'l', 4), ('fsqrt', 'sqrt(%s)*0.0625', 'c', 4),
                          ('frsqrt', 'inversesqrt(%s)*0.0625', 'c', 4), ('frcp', '0.0625/%s', 'c', 3)):
        for k, p in enumerate(P[:n]):
            add('%s_%s' % (op, ''.join('xyzw'[x] for x in p)), op, 'vec4(%s)' % ', '.join(e % ('%s.%s' % (var, 'xyzw'[x])) for x in p), {'L%d' % i: x for i, x in enumerate(p)},
                held=k == n - 1 and n > 3)
    return out, G3.VERT


# ------------------------------------------------------------------ compile + check
def compile_all(S, out, vert=None, jobs=6):
    """glslc + spirv-val + the opcode check of alu_gen.ops (the intended operation is there); -> list of failures"""
    import paths
    G = paths.glslc(); val, dis = AG.tool('spirv-val'), AG.tool('spirv-dis'); os.makedirs(out + '/spv', exist_ok=True); os.makedirs(out + '/src', exist_ok=True)
    def sh(*a): return subprocess.run(a, capture_output=True, text=True)
    def go(s):
        if s['kind'] == 'g':
            d = '%s/tex/%s' % (out, s['name']); os.makedirs(d, exist_ok=True); bad = ''
            for fn, src, st in (('tri.vert', vert, 'vert'), ('tri.frag', s['frag'], 'frag')):
                p = '%s/src/%s.%s' % (out, s['name'], st); open(p, 'w').write(src)
                r = sh(G, '--target-env=vulkan1.1', '-fshader-stage=' + st, p, '-o', '%s/%s.spv' % (d, fn)); bad += r.stderr if r.returncode else ''
                if not r.returncode and sh(val, '--target-env', 'vulkan1.1', '%s/%s.spv' % (d, fn)).returncode: bad += 'spirv-val'
            return (s['name'], bad) if bad else None
        p = '%s/src/%s.comp' % (out, s['name']); spv = '%s/spv/%s.spv' % (out, s['name']); open(p, 'w').write(s.get('src') or shell(s))
        r = sh(G, '-O', '-o', spv, p)
        if r.returncode: return s['name'], r.stderr
        if sh(val, spv).returncode: return s['name'], 'spirv-val'
        t = sh(dis, spv).stdout; have = set(re.findall(r'\b(Op[A-Z]\w+)', t)) | set(re.findall(r'OpExtInst %\w+ %\w+ (\w+)', t))
        miss = [n for n in s['need'] if not any(a in have for a in n.split('|'))]
        return (s['name'], 'missing %s, has %s' % (miss, sorted(have)[:40])) if miss else None
    with ThreadPoolExecutor(jobs) as ex: return [x for x in ex.map(go, S) if x]
