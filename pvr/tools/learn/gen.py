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
    if s.get('f16'): b += ''.join('f16vec2 h%d=unpackFloat2x16(r%d);' % (i, i) for i in (range(N) if s.get('pre16') else sorted(set(s['srcs']))))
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
tmpl('floor', 1, 1, lambda m, q: one(U('floor(%s)' % F(q[0])), [('mov', dict(C=q[0]), {'round': 'floor'}, m)], ['Floor']), rows=1)   # ceil = -floor(-x), 2 groups; trunc, roundEven 6 and 11 (learn1)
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

# f16 with a table constant, saturate and negate: the commonest half forms of the colour path
def h1(op, g, sl, at=None):
    """packed result, one f16 source (and a constant)"""
    def b(m, q):
        lab = [(op, sl(q, d), dict({'t' + k: T16[d] for k, x in sl(q, d).items() if isinstance(x, int)}, tD=T16[d], **(at or {})), m) for d in (0, 1)]
        return one('packFloat2x16(f16vec2(%s,%s))' % tuple(g % tuple(H(x, d) for x in q) for d in (0, 1)), lab, [], f16=1)
    return b
for k in (0.5, 2.0, 0.25): tmpl('h_mulk%g' % k, 2, 1, h1('mul', '%%s*%r' % k, lambda q, d, k=k: dict(A='K:%g' % k, B=q[0])), rows=2)
tmpl('h_addk', 2, 1, h1('add', '%s+0.5', lambda q, d: dict(A='K:0.5', C=q[0])), rows=2)
tmpl('h_sat', 2, 1, h1('mov', 'clamp(%s,float16_t(0.0),float16_t(1.0))', lambda q, d: dict(C=q[0]), {'sat': 1}), rows=2)
tmpl('h_sub', 2, 2, h1('add', '%s-%s', lambda q, d: dict(A=q[0], C=q[1]), {'negC': 1}), rows=3)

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
# learn1: byte 1, byte 2 and unorm came out as the same group up to one unexplained bit, so they are captured again on common
# rows: any difference between two shaders of a row is then the byte / half / scale select
LOCK = [('u8f', {'byte': 'b%d' % k}, 'float((r%%d>>%du)&255u)' % (8 * k), 'OpConvertUToF') for k in range(4)]
LOCK += [('un8f', {'lane': c}, 'unpackUnorm4x8(r%d).' + c, 'UnpackUnorm4x8') for c in 'xyzw']
LOCK += [('u16f', {'half': T16[k]}, 'float((r%%d>>%du)&65535u)' % (16 * k), 'OpConvertUToF') for k in range(2)]


def locked():
    out = []
    for m, q in ((6, 3), (5, 0), (7, 4)):
        for f, at, e, need in LOCK:
            out.append(dict(name='lk_%s_%s_%d_%d' % (f, list(at.values())[0], m, q), kind='c', fam=f, n=8, m=m, srcs=[q], out={m: U(e % q)}, labels=None, need=[need], f16=0,
                            vars=dict(D=m, A=q), attrs=at, held=False, why='locked rows', target=4))
    return out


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
        if fam in solved:                                        # known ground: two new rows that test the model's claims
            if lab0:
                for _ in range(2): push(make(t, *next(rows(t, rnd, None)), True, 'held out'))
            continue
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
    for a, b in (('mul_absa', 'mul'), ('mul_absb', 'mul'), ('fma_negc', 'fma')):
        for x in [y for y in list(done) + S if y['fam'] == a and not y['held']][:1]: push(make(TMPL[b], x['n'], x['m'], x['srcs'], False, 'pair'))
    for x in wide_rows(rnd) + locked() + textures() + vertices() + const_shells16():
        if x.get('labels') and not undecided(x) or x['fam'] in solved and x.get('n', 0) <= 16: continue
        if x['name'] in used: empty.add(x['fam'])
        push(x)
    return controls() + S, sorted(empty - {x['fam'] for x in S})


def wide_rows(rnd):
    """registers 16-23: 24-element shell"""
    out = []
    R1 = [('add', 18, [21, 5]), ('add', 4, [23, 17]), ('mul', 22, [20, 19]), ('mul', 9, [17, 6]), ('fma', 20, [23, 18, 16]), ('fma', 16, [21, 3, 22])]
    # second round: destinations and sources on both sides of 16, rows without a register rename in the first round (m > 16)
    R2 = [('add', 19, [22, 4]), ('add', 23, [18, 20]), ('add', 17, [19, 21]), ('mul', 21, [22, 17]), ('mul', 18, [23, 6]), ('mul', 20, [21, 16]), ('mul', 5, [20, 18]),
          ('fma', 19, [21, 16, 20]), ('fma', 22, [17, 23, 9]), ('fma', 23, [22, 19, 17]), ('min', 21, [20, 23]), ('max', 18, [22, 19])]
    for t, m, q in R1 + R2:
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


def const_shells16():
    """the same for packed f16 operations: does every constant have a half entry, and which"""
    out = []
    for n, ks in enumerate(KSETS):
        for op in ('mul', 'add'):
            o, lab = {}, []
            for k, K in enumerate(ks):
                o[k] = 'packFloat2x16(h%d%sfloat16_t(%r))' % (k, '*' if op == 'mul' else '+', K)
                lab.append((op, {'A': 'K:%g' % K, 'B' if op == 'mul' else 'C': k}, {'t' + ('B' if op == 'mul' else 'C'): 'x2', 'tD': 'x2'}, k))
            out.append(dict(name='k16_%s_%d' % (op, n), kind='c', fam='k16_' + op, n=8, m=None, srcs=[], pre16=1, out=o, labels=lab, multi=1, need=[], f16=1, vars={}, attrs={}, held=False, why='constant', target=6))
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


# ------------------------------------------------------------------ texture sampling in compute (learncap.c kind t)
def textures():
    """one sample per shader, one thing changed at a time from the base (coordinates r4, r5, level 0.0, no offset, texture 1, four
    channels to o0-o3): destination, coordinate registers, level (constant / register), offset, binding, channels, op, a second sample"""
    out = []
    def add(tag, xy=(4, 5), lod='0.0', off=None, tex=1, ch='xyzw', at=(0, 1, 2, 3), op='sample', lodr=-1, expr=None, extra='', shape='tex'):
        co = 'vec2(%s,%s)' % (F(xy[0]), F(xy[1])); T = 'T%d' % tex
        e = expr or {'sample': 'textureLod(%s,%s,%s)' % (T, co, lod) if off is None else 'textureLodOffset(%s,%s,%s,ivec2(%d,%d))' % (T, co, lod, *off),
                     'fetch': 'texelFetch(%s,ivec2(int(r%d),int(r%d)),0)' % (T, *xy), 'gather': 'textureGather(%s,%s)' % (T, co)}[op]
        body = ('uint b=gl_LocalInvocationIndex;' + ''.join('uint r%d=v[b+%du];' % (k, 32 * k) for k in range(8)) + 'vec4 t=%s;%s' % (e, extra))
        o = ['r%d' % k for k in range(8)]
        for c, m in zip(ch, at): o[m] = 'floatBitsToUint(t.%s)' % c
        src = ('#version 450\nlayout(local_size_x=32) in;\nlayout(std430,binding=0) buffer B{uint v[];};\nlayout(binding=1) uniform sampler2D T1;\nlayout(binding=2) uniform sampler2D T2;\nvoid main(){'
               + body + ''.join('v[b+%du]=%s;' % (256 + 32 * k, o[k]) for k in range(8)) + '}\n')
        out.append(dict(name='tx_' + tag, kind='t', fam=shape, n=8, m=None, srcs=[], out={}, src=src, labels=None, need=[], f16=0, attrs=dict(op=op, ch=ch), held=False, why='texture',
                        vars=dict(X=xy[0], Y=xy[1], D=at[0], L=lodr + 1, U=(off or (0, 0))[0] & 15, V=(off or (0, 0))[1] & 15, T=tex), target=10))
    add('base')
    for xy in ((5, 4), (6, 7), (7, 5), (4, 6), (5, 6), (7, 4)): add('xy%d%d' % xy, xy)
    for l in ('1.0', '2.0', '0.5'): add('lod' + l.replace('.', 'p'), lod=l)
    for r in (6, 7): add('lodr%d' % r, lod=F(r), lodr=r)
    for o in ((1, 0), (0, 1), (3, 2), (-1, 4), (7, -8), (-3, -2)): add('off%d_%d' % (o[0] & 15, o[1] & 15), off=o)
    add('t2', tex=2); add('t2xy67', (6, 7), tex=2)
    for ch in ('x', 'y', 'z', 'w', 'xy', 'xyz', 'yw'): add('ch_' + ch, ch=ch, at=tuple(range(len(ch))))
    for at in ((4, 5, 6, 7), (2, 3, 4, 5), (3, 2, 1, 0)): add('at%d%d' % at[:2], (0, 1) if at[0] != 3 else (4, 5), at=at)
    add('fetch', op='fetch'); add('fetch67', (6, 7), op='fetch'); add('gather', op='gather')
    add('two', extra='t+=textureLod(T2,vec2(%s,%s),0.0);' % (F(6), F(7)), shape='tex2'); add('dep', extra='t=textureLod(T2,t.xy,0.0);', shape='tex2')
    return out


# ------------------------------------------------------------------ vertex shaders (captri draw) and the compile-only graphics test
UVF = [(3 + 2 * k) / 128 for k in range(16)] + [(37 + 2 * k) / 128 for k in range(8)]     # captri3.c / captri5.c push block


def vertices():
    """one ALU operation on attributes (R), push constants (S) and table constants (K) into one varying component"""
    RN = dict(z='pos.z', w='pos.w', q0='q.x', q1='q.y', q2='q.z', q3='q.w')
    def t(o):
        if o[0] == 'R': return RN[o[1]]
        if o[0] == 'K': return repr(o[2])
        k = int(o[1][1:]); return 'u.m[%d][%d]' % (k // 4, k % 4) if k < 16 else 'u.%s.%s' % ('ab'[k // 4 - 4], 'xyzw'[k % 4])
    R = lambda n: ['R', n, 0.0]; S = lambda k: ['S', 'u%d' % k, UVF[k]]; K = lambda v: ['K', repr(v), v]
    G = dict(mul='(%s * %s)', add='(%s + %s)', sub='(%s - %s)', fma='fma(%s, %s, %s)', nfma='(-(%s * %s) + %s)', min='min(%s, %s)', max='max(%s, %s)')
    J = [('mul', R('q1'), R('w')), ('mul', S(9), K(0.75)), ('add', R('q2'), R('z')), ('add', K(0.25), R('q3')), ('sub', K(0.5), R('q2')), ('sub', S(18), R('z')), ('fma', R('q0'), R('q1'), R('z')),
         ('fma', S(6), R('q2'), R('w')), ('fma', R('q3'), R('z'), K(0.5)), ('nfma', R('q1'), S(3), S(17)), ('min', S(5), R('q1')), ('min', R('q3'), S(16)), ('max', S(20), R('z')), ('mul', S(11), K(2.0))]
    out = []
    for i, (op, *a) in enumerate(J):
        e = G[op] % tuple(t(x) for x in a)
        vert = ('#version 450\nlayout(location = 0) in vec4 pos;\nlayout(location = 1) in vec4 q;\nlayout(push_constant) uniform U { mat4 m; vec4 a; vec4 b; } u;\n'
                'layout(location = 0) out vec4 v;\nvoid main() {\n  v = vec4(%s, 0.46875, 0.53125, 0.59375);\n  gl_Position = pos;\n}\n' % e)
        out.append(dict(name='v%02d_%s_%s' % (i, op, ''.join(x[0] for x in a)), kind='v', fam='vertex', vert=vert, comps=[[op] + a], vars={}, attrs={}, held=False, why='vertex form', target=11))
    return out


VFRAG = '#version 450\nlayout(location = 0) in vec4 v;\nlayout(location = 0) out vec4 o;\nvoid main() { o = v; }\n'


def probes(spec):
    """captures that exist (cap13), made again without a submit: is a compile-only graphics dump the same program?"""
    return [dict(name='p_' + n, kind='p', fam='probe', vert=spec[n]['vert'], comps=spec[n]['comps'], old='cap13/out/' + n, vars={}, attrs={}, held=False, why='compile-only graphics test', target=0)
            for n in ('i02_mul_SR', 'i21_fma_RKS', 'i09_add_RS', 'a_aff')]


# ------------------------------------------------------------------ fragment shaders, compile only (learncap.c kind f = captri12x.c that stops)
FHEAD = ('#version 450\n#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require\n#extension GL_EXT_shader_explicit_arithmetic_types_int16 : require\n'
         '#extension GL_EXT_shader_16bit_storage : require\n')
TEXD = 'layout(set = 0, binding = 0) uniform sampler2D t;\n'
TEX2D = TEXD + 'layout(set = 0, binding = 1) uniform sampler2D t1;\n'
TEX3D = TEX2D + 'layout(set = 0, binding = 2) uniform sampler2D t2;\n'
U2 = 'layout(set = 0, binding = 4) uniform B2 { float bias; float k; } u2;\n'
VARY = 'layout(location = 0) %s in vec2 uv;\nlayout(location = 1) %s in %svec4 col;\n'
TARG, UARG = 'tex=1 texw=4 texh=4 pattern=grad', 'ubo=1 ubo2=1 need16=1'
S0 = 'texture(t, uv, u2.bias)'


def fvert():
    """tri.vert with the two varyings every shader below declares (no_perspective, not foldable)"""
    sys.path.insert(0, os.path.join(HERE, '..', '..', 'sh'))
    import gencapintr3 as G3
    v = open(os.path.join(HERE, '..', '..', 'sh', 'tri.vert')).read().replace('vec2 c = p.v', 'vec2 cc = p.v').replace('(c.y + 1.0)', '(cc.y + 1.0)').replace('vec4(c.x, y', 'vec4(cc.x, y')
    v = v.replace('void main() {\n', 'layout(location = 0) noperspective out vec2 uv;\nlayout(location = 1) noperspective out vec4 col;\nvoid main() {\n', 1)
    return v.replace('0.5, 1.0);\n', '0.5, 1.0);\n  uv = cc * 0.25 + 0.5;\n  col = vec4(cc.x, y, cc.x + y, 1.0) * float(p.n);\n', 1), G3


def frag3():
    """round 3: a grid of small colour programs, own GLSL: products of varying colour, one biased texture sample and a uniform
    (float / half), then samplers and coordinates, 2-3 textures, derivatives, maths, compare / select, narrow uniforms, tile reads"""
    V, G3 = fvert(); out = []
    def add(name, fam, body, decl='', args='', v=None, half=False, pre='', attrs=None, outd=None, held=False):
        q = 'mediump ' if half else ''
        fr = (FHEAD + ('#extension GL_EXT_shader_8bit_storage : require\n#extension GL_EXT_shader_explicit_arithmetic_types_int8 : require\n' if 'uint8_t' in decl else '')
              + decl + VARY % ('noperspective', 'noperspective', q) + (outd or 'layout(location = 0) out %svec4 o;\n' % q) + 'void main() {\n%s  o = %s;\n}\n' % (pre, body))
        out.append(dict(name='f_' + name, kind='f', fam='f_' + fam, frag=fr, vert3=V, args=('format=bgra8 ' + args).strip() + (' bit8=1' if 'uint8_t' in decl else ''), vars=v or {}, attrs=attrs or {}, held=held,
                        why='position', target=12))
    B1 = lambda ty, off=148: G3.ubo([(off, ty, 'h')])
    # products
    for vv in (0, 1):
        for s in ('', 'rgba', 'aaaa', 'rrrr'):
            for k in ('', 'f', 'h'):
                for al in ('same', 'k', 'one'):
                    if not vv and not s or not k and al == 'k': continue
                    if (s == 'rrrr' and (vv, k, al) not in ((0, 'h', 'same'), (1, 'h', 'same'))) or al == 'one' and k == 'f' or al == 'k' and k == 'h' and s: continue      # keeps the batch short
                    tr = (['col.rgb'] if vv else []) + (['s.' + {'rgba': 'rgb', 'aaaa': 'aaa', 'rrrr': 'rrr'}[s]] if s else []); ta = (['col.a'] if vv else []) + (['s.' + s[-1]] if s else [])
                    K = {'f': ['u.h'], 'h': ['float(u.h)'], '': []}[k]; at = dict(v=str(vv), s=s or '-', k=k or '-', alpha=al)
                    body = 'vec4(%s, %s)' % (' * '.join(tr + K), {'same': ' * '.join(ta), 'k': ' * '.join(ta + K), 'one': '1.0'}[al])
                    d = (TEXD + U2 if s else '') + (B1({'f': 'float', 'h': 'float16_t'}[k]) if k else ''); a = ' '.join(([TARG] if s else []) + ([UARG] if s or k else []))
                    pre = '  vec4 s = %s;\n' % S0 if s else ''
                    add('p%d%s%s_%s' % (vv, s[:1] and s[0] + s[-1], k, al), 'prod', body, d, a, pre=pre, attrs=at)
                    if k == 'h' and al == 'same': add('m%d%s_%s' % (vv, s[:1] and s[0] + s[-1], al), 'prodm', body.replace('float(u.h)', 'u.h') if not s and not vv else body, d, a, pre=pre.replace('vec4', 'mediump vec4', 1), half=True, attrs=at)
    F1 = B1('vec4', 32)
    # a uniform per channel; 1.0 for a moved alpha is what compiler varying::select_pixel makes of colour x half
    add('p1v_k', 'prod', 'col * u.h', F1, UARG, attrs=dict(v='1', s='-', k='v', alpha='k')); add('p1v_same', 'prod', 'vec4(col.rgb * u.h.rgb, col.a)', F1, UARG, attrs=dict(v='1', s='-', k='v', alpha='same'))
    # sampler and coordinate forms, times a float uniform
    for n, e in (('nobias', 'texture(t, uv)'), ('kbias', 'texture(t, uv, 0.5)'), ('lod0', 'textureLod(t, uv, 0.0)'), ('lodu', 'textureLod(t, uv, u2.bias)'), ('off10', 'textureOffset(t, uv, ivec2(1, 0), u2.bias)'),
                 ('yx', 'texture(t, uv.yx, u2.bias)'), ('so', 'texture(t, uv * u.h.xy + u.h.zw, u2.bias)'), ('ku', 'texture(t, uv + vec2(0.25, 0.5), u2.bias)'),
                 ('uo', 'texture(t, uv + u.h.xy, u2.bias)'), ('ko', 'texture(t, uv * 0.5, u2.bias)'), ('cc', 'texture(t, col.xy, u2.bias)'), ('cl', 'texture(t, clamp(uv, u.h.xy, u.h.zw), u2.bias)')):
        for m in ('id', 'mul') if n in ('nobias', 'kbias', 'so', 'uo') else ('mul',): add('s_%s_%s' % (n, m), 'samp', e + (' * u2.k' if m == 'mul' else ''), TEXD + U2 + F1, TARG + ' ' + UARG, attrs=dict(form=n, use=m))
    for f in ('linear', 'nearest'): add('s_%s' % f, 'filter', S0, TEXD + U2, '%s %s filter=%s' % (TARG, UARG, f), attrs=dict(f=f))
    # two and three textures
    A2, A3 = TARG + ' tex2=1 ' + UARG, TARG + ' tex2=1 ntex=3 ' + UARG
    s1, s1c, s2 = 'texture(t1, uv, u2.bias)', 'texture(t1, col.xy, u2.bias)', 'texture(t2, uv, u2.bias)'
    for n, e, d, a in (('add', S0 + ' + ' + s1, TEX2D, A2), ('mul', S0 + ' * ' + s1, TEX2D, A2), ('mask', S0 + ' * ' + s1 + '.a', TEX2D, A2), ('maskc', S0 + ' * ' + s1c + '.a', TEX2D, A2), ('mixk', 'mix(%s, %s, u2.k)' % (S0, s1), TEX2D, A2),
                       ('over', '%s + (1.0 - s.a) * %s' % ('s', s1), TEX2D, A2), ('mix3', 'mix(%s, %s, %s.a)' % (S0, s1, s2), TEX3D, A3), ('add3', '%s * u2.k + %s + %s' % (S0, s1, s2), TEX3D, A3), ('mul3', '%s * %s.a * %s.r' % (S0, s1, s2), TEX3D, A3)):
        add('t_' + n, 'multi', e, d + U2, a, pre='  vec4 s = %s;\n' % S0 if 's.a' in e else '', attrs=dict(form=n))
    # derivatives
    for n, e in (('fwx', 'fwidth(uv.x)'), ('fwy', 'fwidth(uv.y)'), ('fw2', 'fwidth(uv).x + fwidth(uv).y'), ('fwc', 'fwidth(col.z)'), ('dx2', 'length(dFdx(uv))'), ('len', 'fwidth(length(uv))'),
                 ('aa', 'clamp(0.5 - uv.x / fwidth(uv.x), 0.0, 1.0)'), ('aal', 'clamp(0.5 - (length(uv) - 0.5) / fwidth(length(uv)), 0.0, 1.0)'), ('aau', 'clamp((u2.k - abs(uv.y)) / fwidth(uv.y), 0.0, 1.0)')):
        add('d_' + n, 'deriv', 'col * (%s)' % e, U2, UARG, attrs=dict(form=n))
        if n in ('fwx', 'fw2', 'aa'): add('dm_' + n, 'derivm', 'col * float(float16_t(%s))' % e, U2, UARG, attrs=dict(form=n))
    # maths on the varying colour
    for n, e in (('sqrt', 'sqrt(col)'), ('rsqrt', 'inversesqrt(col)'), ('div', 'vec4(col.rgb / col.a, col.a)'), ('divm', 'vec4(col.rgb / max(col.a, 0.001), col.a)'), ('len2', 'vec4(length(uv))'), ('len3', 'vec4(length(col.xyz))'),
                 ('nrm', 'vec4(normalize(col.xyz), 1.0)'), ('dot3u', 'vec4(vec3(dot(col.rgb, u.h.rgb)), col.a)'), ('dot4u', 'vec4(dot(col, u.h))'), ('maxk', 'max(col, 0.25)'), ('clampu', 'clamp(col, 0.0, u2.k)'),
                 ('one_m', '1.0 - col'), ('fma', 'col * u.h + 0.25'), ('floor', 'floor(col * 4.0) * 0.25')):
        add('m_' + n, 'math', e, U2 + F1, UARG, attrs=dict(form=n))
        if n in ('sqrt', 'rsqrt', 'div', 'dot3u', 'fma'): add('mm_' + n, 'mathm', e, U2 + F1, UARG, half=True, attrs=dict(form=n))
    # compare and select
    for n, e in (('gt0', 'col.a > 0.0 ? col : u.h'), ('gtu', 'col.a > u2.k ? col : u.h'), ('ch', 'vec4(col.r > 0.5 ? 1.0 : 0.0, col.g > 0.5 ? 1.0 : 0.0, col.b, col.a)'), ('and', '(col.a > 0.0 && col.a < 1.0) ? col : u.h'),
                 ('uni', 'u2.k > 0.5 ? col : u.h'), ('step', 'col * step(0.5, uv.x)'), ('smooth', 'col * smoothstep(0.25, 0.75, uv.x)')):
        add('c_' + n, 'sel', e, U2 + F1, UARG, attrs=dict(form=n))
    # narrow and half uniforms at several offsets
    for ty, off, e in [('uint8_t', o, 'float(uint(u.h)) / 255.0') for o in (0, 1, 2, 3)] + [('uint16_t', o, 'float(uint(u.h)) / 65535.0') for o in (0, 2)] + [('float16_t', o, 'float(u.h)') for o in (0, 2, 4, 6)] + [('uint', 0, 'float(u.h)')]:
        add('u_%s_%d' % (ty.split('_')[0], off), 'narrow', 'col * (%s)' % e, G3.ubo([(off, ty, 'h')]), UARG, attrs=dict(ty=ty), v=dict(W=off >> 2, B=off & 3))
    for ty in ('uint', 'uint16_t', 'uint8_t'): add('u_flag_%s' % ty.split('_')[0], 'flag', '(uint(u.h) & 1u) != 0u ? col : col.bgra', G3.ubo([(4, ty, 'h')]), UARG, attrs=dict(ty=ty))
    add('u_h4', 'halfvec', 'col * vec4(u.h)', G3.ubo([(16, 'f16vec4', 'h')]), UARG); add('u_h4s', 'halfvec', 'col * vec4(u.h.wzyx)', G3.ubo([(16, 'f16vec4', 'h')]), UARG)
    H3 = G3.ubo([(16, 'f16vec4', 'a'), (24, 'f16vec4', 'b'), (32, 'f16vec4', 'c'), (40, 'f16vec4', 'e')])
    add('u_mrow', 'halfvec', 'vec4(dot(col, vec4(u.a)), dot(col, vec4(u.b)), dot(col, vec4(u.c)), col.a)', H3, UARG); add('u_mcol', 'halfvec', 'col.r * vec4(u.a) + col.g * vec4(u.b) + col.b * vec4(u.c) + vec4(u.e)', H3, UARG)
    # colour 0 read in place (three attachments, 1 and 2 memoryless)
    IP = 'layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput ip;\n'; IA = 'natt=3 attfmts=rgba16f,r32f trmask=6 inatt=1 inattk=0 '
    for n, e in (('mulu', 'd * u2.k'), ('mulv', 'd * col'), ('addv', 'd + col'), ('over', 'col + d * (1.0 - col.a)'), ('unp', 'vec4(d.rgb / max(d.a, 0.001), d.a)'), ('dot', 'vec4(vec3(dot(d.rgb, u.h.rgb)), d.a)'), ('swz', 'd.bgra * u2.k')):
        add('i_' + n, 'inplace', e, IP + U2 + F1, IA + UARG, pre='  vec4 d = subpassLoad(ip);\n', attrs=dict(form=n))
    # position input, extra constant targets
    for n, e in (('xy', 'col * fract(gl_FragCoord.x * 0.25)'), ('two', 'col * fract((gl_FragCoord.x + gl_FragCoord.y) * 0.25)')): add('fc_' + n, 'coord', e, '', '', attrs=dict(form=n))
    O3 = 'layout(location = 0) out vec4 o;\nlayout(location = 1) out vec4 o1;\nlayout(location = 2) out float o2;\n'
    add('mrt_v', 'mrt', 'col', '', IA.replace(' inatt=1 inattk=0', ''), pre='  o1 = vec4(0.25);\n  o2 = 0.5;\n', outd=O3); add('mrt_vk', 'mrt', 'col * u2.k', U2, IA.replace('inatt=1 inattk=0', '') + UARG, pre='  o1 = col;\n  o2 = 0.0;\n', outd=O3)
    # controls: captures of round 1, drawn then, compile only now
    old, vert = fragments()
    for s in old:
        if s['name'] in ('fwidth_xyzw', 'h_w1h', 'us_w0l'): out.insert(0, dict(s, name='q_' + s['name'], kind='f', fam='probe', vert3=vert, old='learn1/out/' + s['name'], held=False, why='compile-only fragment test', target=0))
    return out


def vert3():
    """round 3 vertex programs (captri6.c that stops): matrix to position next to one or two scaled coordinates and a colour, attributes in
    registers 0-3, 4-7 and 8-9 (half4)"""
    H = ('#version 450\nlayout(location = 0) in vec4 pos;\nlayout(location = 1) in vec4 q;\nlayout(location = 2) in vec4 c;\nlayout(set = 0, binding = 3) uniform U { mat4 m; vec4 so; vec4 b; } u;\n'
         'layout(set = 0, binding = 4) uniform U2 { vec4 a; vec4 b; vec4 c; vec4 d; } u2;\n')
    O = {'uv': 'layout(location = %d) noperspective out vec2 uv;\n', 'uw': 'layout(location = %d) noperspective out vec2 uw;\n', 'col': 'layout(location = %d) noperspective out vec4 col;\n', 'f': 'layout(location = %d) noperspective out float f;\n'}
    P, A, B_, C = 'gl_Position = u.m * pos;', 'uv = q.xy * u2.a.xy + u2.a.zw;', 'uw = q.zw * u2.b.xy + u2.b.zw;', 'col = c;'
    J = [('p', [P]), ('p_c', [P, C]), ('p_a_c', [P, A, C]), ('p_a_b', [P, A, B_]), ('p_a_b_c', [P, A, B_, C]), ('c_a_p', [C, A, P]), ('a_b_p_c', [A, B_, P, C]), ('p_ck', [P, 'col = c * u2.c;']), ('p_ck1', [P, 'col = c * u2.c.x;']), ('p_a_ck', [P, A, 'col = c * u2.c;']),
         ('p_f', [P, 'f = min(q.x, u2.c.x);']), ('p_fm', [P, 'f = max(q.w, u2.c.y) * u2.c.z;']), ('p_fd', [P, 'f = q.x / u2.c.x;']), ('p_fs', [P, 'f = q.x < u2.c.x ? q.y : q.z;']), ('p_uvq', [P, 'uv = q.xy;', C]), ('mixr', ['gl_Position = vec4(mix(u2.a.xy, u2.a.zw, q.xy) * u2.b.xy + u2.b.zw, 0.0, 1.0);', C]),
         ('mixm', ['gl_Position = u.m * vec4(mix(u2.a.xy, u2.a.zw, q.xy), 0.0, 1.0);', C]), ('p_off', ['gl_Position = u.m * vec4(pos.xy * u2.c.xy + u2.c.zw, 0.0, 1.0);', A]), ('p_dot', [P, 'f = dot(q, u2.c);']), ('p_two', [P, 'f = (q.x + q.y) * u2.c.x + q.z * q.w;'])]
    out = []
    for n, L in J:
        read = [x for x in O if any(l.startswith(x + ' =') for l in L)]     # the fragment reads them all, or the vendor drops the output
        o = ''.join(O[x] % k for k, x in enumerate(read))
        out.append(dict(name='w_' + n, kind='p', fam='vert3', vert=H + o + 'void main() {\n  ' + '\n  '.join(L) + '\n}\n', frag='#version 450\n' + o.replace(' out ', ' in ') + 'layout(location = 0) out vec4 o;\nvoid main() { o = %s; }\n' % (' + '.join({'uv': 'uv.xyxy', 'uw': 'uw.yxyx', 'col': 'col', 'f': 'vec4(f)'}[x] for x in read) or 'vec4(0.25, 0.5, 0.75, 1.0)'),
                        args='vb=1 vcomp=4 vm=1 a2=1 a3=1 ubo=2', vars={}, attrs={}, held=False, why='position', target=13))
    return out


# ------------------------------------------------------------------ round 4, compile only
SMOOTH = lambda x: x.replace('noperspective ', '')
P3 = 'learn3/out/f_'


def frag4():
    """round 4: what keeps the most iOS binds off Smelt after round 3 (SOLVER-NOTES has the counts). Own GLSL. `pred` = the whole
    program expected, as a learn3 capture (base) with named field edits; learn.py freezes the words. Groups:
    colour x block (the failed blind test of 3f09654, again), a uniform per channel (sample x colour x h), blended writes, clamped
    coordinates, alpha 1, premultiply by flag, the ALU tail after an in-place read, dither, luma, start word, sdf, path coverage"""
    V, G3 = fvert(); out = []
    def add(name, fam, body, decl='', args='', pre='', smooth=False, pred=None, attrs=None, outd=None):
        fr = (FHEAD + ('#extension GL_EXT_shader_8bit_storage : require\n#extension GL_EXT_shader_explicit_arithmetic_types_int8 : require\n' if 'uint8_t' in decl else '')
              + decl + VARY % ('noperspective', 'noperspective', '') + (outd or 'layout(location = 0) out vec4 o;\n') + 'void main() {\n%s  %s;\n}\n' % (pre, body if outd else 'o = ' + body))
        out.append(dict(name='f_' + name, kind='f', fam='f4_' + fam, frag=SMOOTH(fr) if smooth else fr, vert3=SMOOTH(V) if smooth else V, args=('format=bgra8 ' + args).strip() + (' bit8=1' if 'uint8_t' in decl else ''),
                        vars={}, attrs=attrs or {}, held=False, pred=pred, why='position', target=14))
    U = lambda *f: G3.ubo(list(f)); F4 = lambda o, n='h': (o, 'vec4', n); H4 = lambda o, n='h': (o, 'f16vec4', n)
    TU, S = TARG + ' ' + UARG, '  vec4 s = %s;\n' % S0; BL = ' blend=3'

    # 1. colour x four factors, no texture: 3f09654's program. A = the register the factor lands in: 3.. for a float vec4 (learn3 f_p1v_k),
    #    0.. for a half4 the per-draw program widens (f_u_h4)
    cb = lambda base, A, **k: dict(kind='colour_x_block', base=P3 + base, A=A, **k)
    for o in (0, 64, 112): add('cb_v%d' % o, 'cb', 'col * u.h', U(F4(o)), UARG, pred=cb('p1v_k', (3, 4, 5, 6)))
    for o in (8, 24, 40): add('cb_h%d' % o, 'cb', 'col * vec4(u.h)', U(H4(o)), UARG, pred=cb('u_h4', (0, 1, 2, 3)))
    add('cb_vsm', 'cb', 'col * u.h', U(F4(32)), UARG, smooth=True, pred=cb('p1v_k', (3, 4, 5, 6), smooth=1)); add('cb_hsm', 'cb', 'col * vec4(u.h)', U(H4(16)), UARG, smooth=True, pred=cb('u_h4', (0, 1, 2, 3), smooth=1))
    add('cb_vsw', 'cb', 'col * u.h.wzyx', U(F4(32)), UARG, pred=cb('p1v_k', (6, 5, 4, 3))); add('cb_vbl', 'cb', 'col * u.h', U(F4(32)), UARG + BL, pred=cb('p1v_k', (3, 4, 5, 6), blend=1))
    add('cb_hxw', 'cb', 'col * vec4(u.h.xxx, u.h.w)', U(H4(16)), UARG); add('cb_h1', 'cb', 'vec4(col.rgb * float(u.h), col.a * float(u.g))', U((148, 'float16_t', 'h'), (150, 'float16_t', 'g')), UARG); add('cb_f1', 'cb', 'vec4(col.rgb * u.h, col.a * u.g)', U((16, 'float', 'h'), (20, 'float', 'g')), UARG)

    # 2. a factor per output channel in the three shapes captured with one factor for all (iOS: h, h, h, 1.0)
    pc = lambda base, A, bias, **k: dict(kind='per_channel', base=P3 + base, A=A, bias=bias, **k)
    for t, x, base in (('aa', 's.aaaa', 'p1aaf_k'), ('ra', 's', 'p1raf_k')):
        for o in (32, 80): add('pc_%s%d' % (t, o), 'pc', 'col * %s * u.h' % x, TEXD + U2 + U(F4(o)), TU, pre=S, pred=pc(base, (11, 12, 13, 14), 15))
        add('pc_%s_bl' % t, 'pc', 'col * %s * u.h' % x, TEXD + U2 + U(F4(32)), TU + BL, pre=S, pred=pc(base, (11, 12, 13, 14), 15, blend=1))
        add('pc_%s_sm' % t, 'pc', 'col * %s * u.h' % x, TEXD + U2 + U(F4(32)), TU, pre=S, smooth=True, pred=pc(base, (11, 12, 13, 14), 15, smooth=1))
        add('pc_%s_h' % t, 'pc', 'col * %s * vec4(u.h)' % x, TEXD + U2 + U(H4(16)), TU, pre=S); add('pc_%s_1' % t, 'pc', 'col * %s * vec4(vec3(u.h), u.g)' % x, TEXD + U2 + U((16, 'float', 'h'), (20, 'float', 'g')), TU, pre=S)
    for t, x, base in (('0ra', 's', 'p0raf_k'), ('0aa', 's.aaaa', 'p0aaf_k')): add('pc_%s' % t, 'pc', '%s * u.h' % x, TEXD + U2 + U(F4(32)), TU, pre=S, pred=pc(base, (11, 12, 13, 14), 15) if t == '0ra' else None)

    # 3. premultiplied-over writes of every write-word form the iOS shapes need: the unblended twin with the blended write word
    bl = lambda base: dict(kind='blend', base=P3 + base, blend=1)
    H1 = U((148, 'float16_t', 'h')); G1 = U((148, 'float', 'h'))
    for v, vv in ((1, 'col.%s * '), (0, '')):
        for t, x in (('ra', ('s.rgb', 's.a')), ('aa', ('s.aaa', 's.a')), ('rr', ('s.rrr', 's.r'))):
            for k, d, e in (('h', H1, 'float(u.h)'), ('f', G1, 'u.h')):
                if t == 'rr' and k == 'f': continue
                add('bl%d%s%s' % (v, t, k), 'blend', 'vec4(%s%s * %s, %s%s)' % (vv % 'rgb' if v else '', x[0], e, vv % 'a' if v else '', x[1]), TEXD + U2 + d, TU + BL, pre=S, pred=bl('p%d%s%s_same' % (v, t, k)))
    add('bl_id', 'blend', 's', TEXD + U2, TU + BL, pre=S, pred=bl('p0ra_same')); add('bl_aaaa', 'blend', 's.aaaa', TEXD + U2, TU + BL, pre=S, pred=bl('p0aa_same')); add('bl_col', 'blend', 'col', '', BL.strip(), pred=bl('p1_same'))
    for k, d, e in (('h', H1, 'float(u.h)'), ('f', G1, 'u.h')):
        for b in ('', BL): add('sw_%s%s' % (k, '_bl' if b else ''), 'swz', 'vec4(s.abg * %s, s.r)' % e, TEXD + U2 + d, TU + b, pre=S)

    # 4. clamped coordinate (iOS: clamp(uv, u.xy, u.zw)), then every use of the sample
    CL = 'clamp(uv, u.lo.xy, u.lo.zw)'; SC = '  vec4 s = texture(t, %s, u2.bias);\n' % CL; LO = F4(32, 'lo')
    add('cl_v', 'clamp', 's * u.k4', TEXD + U2 + U(LO, F4(48, 'k4')), TU, pre=SC, pred=dict(kind='per_channel_clamp', base=P3 + 's_cl_mul', A=(15, 16, 17, 18), oldA=16, bias=19))
    for n, e in (('id', 's'), ('aaaa', 's.aaaa'), ('h1', 'vec4(s.rgb * float(u.h), 1.0)'), ('f1', 'vec4(s.rgb * u2.k, 1.0)'), ('hs', 'vec4(s.rgb * float(u.h), s.a)'), ('hc', 'vec4(col.rgb * s.a * float(u.h), col.a * s.a)')):
        add('cl_' + n, 'clamp', e, TEXD + U2 + U(LO, (148, 'float16_t', 'h')), TU, pre=SC)
    add('cl_id_bl', 'clamp', 's', TEXD + U2 + U(LO), TU + BL, pre=SC); add('cl_id_sm', 'clamp', 's', TEXD + U2 + U(LO), TU, pre=SC, smooth=True); add('cl_max', 'clamp', 's', TEXD + U2 + U(LO), TU, pre=SC.replace(CL, 'max(uv, u.lo.xy)'))
    add('cl_yx', 'clamp', 's', TEXD + U2 + U(LO), TU, pre=SC.replace(CL, 'clamp(uv, u.lo.yx, u.lo.wz)')); add('cl_16', 'clamp', 's', TEXD + U2 + U(F4(112, 'lo')), TU, pre=SC)

    # 5. alpha 1.0, and rgb premultiplied by a flag (a real branch value, and as a factor the command side can fill: a * f + g)
    for b in ('', BL):
        z = '_bl' if b else ''; add('a1_f' + z, 'alpha1', 'vec4(s.rgb * u.h, 1.0)', TEXD + U2 + G1, TU + b, pre=S)
        add('pm_mad' + z, 'premul', 'vec4(s.rgb * (s.a * u.h.x + u.h.y) * u.h.z, s.a)', TEXD + U2 + U(F4(32)), TU + b, pre=S)
    for ty in ('uint8_t', 'uint16_t', 'uint'): add('pm_' + ty.split('_')[0], 'premul', 'vec4(((uint(u.f) & 1u) != 0u ? s.rgb * s.a : s.rgb) * float(u.h), s.a)', TEXD + U2 + U((146, ty, 'f') if ty != 'uint' else (140, ty, 'f'), (148, 'float16_t', 'h')), TU, pre=S)

    # 6. the long ALU tail: colour 0 read in place, unpremultiply, colour matrix, clamp, times a sample, limit, over. One step more each time
    IP = 'layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput ip;\n'; IA = 'natt=3 attfmts=rgba16f,r32f trmask=6 inatt=1 inattk=0 '
    M = U(F4(0, 'a'), F4(16, 'b'), F4(32, 'c'), F4(48, 'd'), F4(64, 'e'), F4(80, 'q')); E = '0.001'
    st = ['  vec4 d = subpassLoad(ip);\n', '  vec3 n = d.rgb * u.q.x / max(d.a, %s);\n' % E, '  vec4 m = n.x * u.a + n.y * u.b + n.z * u.c + d.a * u.d + u.e;\n', '  float al = clamp(m.a, 0.0, 1.0); vec4 p = vec4(m.rgb * al, al);\n', S + '  p *= s.a;\n',
          '  vec3 r = p.rgb / max(p.a, %s); float mx = max(max(r.x, r.y), r.z); vec3 r1 = mx > u.q.y ? r * (u.q.y / mx) : r;\n' % E, '  vec3 r2 = clamp(r, -0.5, u.q.y); p.rgb = (u.q.z > 0.0 ? r1 : r2) * p.a;\n', '  vec4 w = d * (1.0 - p.a) + p;\n']
    ends = ['d', 'vec4(n, d.a)', 'm', 'p', 'p', 'vec4(r1, p.a)', 'p', 'w']
    for k in range(1, 8): add('t%d' % k, 'tail', ends[k], (TEXD if k > 3 else '') + IP + U2 + M, IA + (TARG + ' ' if k > 3 else '') + UARG, pre=''.join(st[:k + 1]))
    add('t8', 'tail', 'vec4(w.rgb * u.q.w, clamp(w.a, 0.0, 1.0))', TEXD + IP + U2 + M, IA + TU, pre=''.join(st)); add('t8c', 'tail', 'vec4(w.rgb * u.q.w, clamp(w.a, 0.0, 1.0))', TEXD + IP + U2 + M, IA + TU, pre=''.join(st).replace('p *= s.a', 'p *= s.a * col.a'))
    for k in (1, 2, 3, 5): add('tv%d' % k, 'tailv', ends[k], U2 + M, UARG, pre=''.join(st[:4] + st[5:k + 1] if k > 4 else st[:k + 1]).replace('subpassLoad(ip)', 'col'))      # the same on a varying: which words belong to the read
    add('ts', 'tail', 'd * s.a', TEXD + IP + U2, IA + TU, pre=st[0] + S); add('tso', 'tail', 'd * (1.0 - s.a) + s', TEXD + IP + U2, IA + TU, pre=st[0] + S)

    # 7. dither: a second texture at the pixel position, small signed noise, limit
    N = '  vec4 z = texture(t1, vec2(uvec2(gl_FragCoord.xy)) / u2.k) - 0.5;\n'; A2 = TARG + ' tex2=1 ' + UARG; Q = U(F4(32, 'q'))
    y = [S + N, '  vec4 c = vec4(s.rgb + z.rgb * u.q.x * s.a, s.a);\n', '  c.a = clamp(s.a + (s.a > 0.0 && s.a < 1.0 ? z.a * u.q.x : 0.0), 0.0, 1.0);\n', '  float lim = any(greaterThan(abs(s.rgb), vec3(s.a))) ? 1e30 : c.a;\n', '  c.rgb = min(c.rgb, vec3(lim * u.q.y)) * u.q.z;\n']
    add('n0', 'dither', 'z', TEX2D + U2 + Q, A2, pre=N); add('n0i', 'dither', 'vec4(vec2(uvec2(gl_FragCoord.xy)) * u2.k, 0.0, 1.0)', U2, UARG)
    for k in range(4): add('n%d' % (k + 1), 'dither', 'c' if k != 2 else 'vec4(c.rgb, lim)', TEX2D + U2 + Q, A2, pre=''.join(y[:k + 2]))
    add('n4_bl', 'dither', 'c', TEX2D + U2 + Q, A2 + BL, pre=''.join(y)); add('n4c', 'dither', 'c * col', TEX2D + U2 + Q, A2, pre=''.join(y))

    # 8. luma of colour 0 through a lookup texture
    L = '  vec4 d = subpassLoad(ip);\n  float l = dot(d.rgb, u.q.xyz);\n'; T = '  float g = texture(t, vec2(l * 0.96875 + 0.015625, 0.5)).r;\n'
    for n, e, pre in (('l0', 'vec4(l)', L), ('l1', 'vec4(g)', L + T), ('l2', 'vec4(d.rgb + g * u.q.w, d.a)', L + T)): add(n, 'luma', e, (TEXD if 'texture' in pre else '') + IP + Q, IA + (TARG + ' ' if 'texture' in pre else '') + 'ubo=1 need16=1', pre=pre)
    for w in ('xyz', 'yzx', 'zxy'): add('l_' + w, 'luma', 'vec4(vec3(dot(col.%s, u.q.xyz)), col.a)' % w, Q, 'ubo=1 need16=1')

    # 9. start word: how many varying components the ALU reads, beside a sample or not
    K = U2; k4 = 'vec4(%s) * u2.k'
    for n, e in (('x', 'col.x'), ('xy', 'col.xyxy'), ('xyz', 'col.xyzx'), ('w', 'col.w'), ('u', 'uv.x'), ('uv', 'uv.xyxy'), ('ux', 'uv.xy, col.xy'), ('uc', 'uv.xy + col.xy, col.zw'), ('m5', 'uv.x * col.x, col.yzw')):
        add('w_' + n, 'start', k4 % e, K, UARG)
        if n in ('x', 'uv', 'ux'): add('w_%s_sm' % n, 'start', k4 % e, K, UARG, smooth=True)
    for n, e in (('sx', 's * col.x'), ('sxy', 's * col.xyxy'), ('sxyz', 's * col.xyzx'), ('sw', 's * col.w'), ('su', 's * uv.x'), ('suv', 's * uv.xyxy'), ('sa', 's + col'), ('s2', 's * texture(t, uv.yx, u2.bias)'), ('s2c', 's * texture(t, col.xy, u2.bias) * col')):
        add('w_' + n, 'start', e, TEXD + K, TU, pre=S)
        if n in ('sx', 'suv'): add('w_%s_sm' % n, 'start', e, TEXD + K, TU, pre=S, smooth=True)

    # 10. rounded shapes with fwidth, one step more each time
    D = ['  vec2 q = abs(uv - 0.5) - u.q.xy;\n', '  float g = length(max(q, 0.0)) - u.q.z;\n', '  g += min(max(q.x, q.y), 0.0);\n', '  float a = clamp(0.5 - g / fwidth(g), 0.0, 1.0);\n']
    for k, e in enumerate(('vec4(q, 0.0, 1.0)', 'vec4(g)', 'vec4(g)', 'col * a')): add('r%d' % k, 'sdf', e, Q, 'ubo=1 need16=1', pre=''.join(D[:k + 1]))
    add('r_ds', 'sdf', 'col * (a * s.a)', TEXD + U2 + Q, TU, pre=''.join(D) + S); add('r_bl', 'sdf', 'col * a', Q, 'ubo=1 need16=1' + BL, pre=''.join(D))

    # 11. path coverage: position against edges, written to colour 2 only
    IB = IA.replace(' inatt=1 inattk=0', ''); O2 = 'layout(location = 2) out float c;\n'
    add('k0', 'path', 'c = 0.0', '', IB, outd=O2); add('k0a', 'path', 'c = u.q.x', Q, IB + 'ubo=1 need16=1', outd=O2)
    # controls: three learn3 programs the predictions are built from, compiled again
    for x in frag3():
        if x['name'] in ('f_p1aaf_k', 'f_u_h4', 'f_s_cl_mul'): out.insert(0, dict(x, name='q4_' + x['name'][2:], fam='probe', attrs={}, old='learn3/out/' + x['name'], why='compile-only fragment test', target=0))
    add('k1', 'path', 'c = clamp(gl_FragCoord.x + 0.5 - col.x, 0.0, 1.0)', '', IB, outd=O2); add('k2', 'path', 'c = (min(gl_FragCoord.x + 0.5, col.y) - max(gl_FragCoord.x - 0.5, col.x)) * col.z', '', IB, outd=O2)
    return out


def vert4():
    """round 4 vertex programs: corners from the vertex number, instance data from attributes, min / max / divide / select chains (the
    path shapes), more than seven registers of attributes and uniforms"""
    H = ('#version 450\nlayout(location = 0) in vec4 pos;\nlayout(location = 1) in vec4 q;\nlayout(location = 2) in vec4 c;\nlayout(set = 0, binding = 3) uniform U { mat4 m; vec4 so; vec4 b; } u;\n'
         'layout(set = 0, binding = 4) uniform U2 { vec4 a; vec4 b; vec4 c; vec4 d; } u2;\nlayout(location = 0) noperspective out vec4 v;\n')
    X, Y = 'float(gl_VertexIndex & 1)', 'float(gl_VertexIndex >> 1)'
    J = [('ix', 'v = vec4(%s);' % X), ('iy', 'v = vec4(%s);' % Y), ('ixy', 'v = vec4(%s, %s, 0.25, 1.0);' % (X, Y)), ('sel', 'v = (gl_VertexIndex & 1) != 0 ? q : c;'), ('rect', 'v = vec4(mix(q.xy, q.zw, vec2(%s, %s)), 0.0, 1.0);' % (X, Y)),
         ('rects', 'v = vec4(mix(q.xy, q.zw, vec2(%s, %s)) * u2.a.xy + u2.a.zw, 0.0, 1.0);' % (X, Y)), ('grow', 'v = vec4(min(q.xy, q.zw) - 1.0, max(q.xy, q.zw) + 1.0);'), ('div', 'v = q / max(c.w, u2.a.x);'), ('ab', 'v = abs(q - c) * u2.a;'),
         ('len', 'v = vec4(length(q.xy - c.xy));'), ('rot', 'v = vec4(q.x * u2.a.x - q.y * u2.a.y, q.x * u2.a.y + q.y * u2.a.x, 0.0, 1.0);'), ('cm', 'v = q * u2.a + c * u2.b + u2.c;'), ('cw', 'v = vec4(q.xyz * c.w, c.w) * u2.d;'), ('two', 'v = vec4(q.xy * u2.a.xy + u2.a.zw, q.zw * u2.b.xy + u2.b.zw) * c;')]
    return [dict(name='w4_' + n, kind='p', fam='vert4', vert=H + 'void main() {\n  gl_Position = pos;\n  %s\n}\n' % e, frag='#version 450\nlayout(location = 0) noperspective in vec4 v;\nlayout(location = 0) out vec4 o;\nvoid main() { o = v; }\n',
                 args='vb=1 vcomp=4 vm=1 a2=1 a3=1 ubo=2', vars={}, attrs={}, held=False, why='position', target=15) for n, e in J]


# ------------------------------------------------------------------ round 5, compile only
ATT3 = ' natt=3 attfmts=rgba16f,r32f trmask=6 c0only=1'


def frag5():
    """round 5: iOS's one common blend state (premultiplied over, all channels) on the shapes that are known unblended. Every program has
    an unblended capture; `pred` is that program after learn.py saturated() (the candidate rule: output groups get the saturate bit, the write
    word its blended twin). Also: iOS's three targets with colours 1 and 2 masked off, rgba8, and alpha 1.0 captured in more than one form"""
    F3, F4 = {x['name']: x for x in frag3()}, {x['name']: x for x in frag4()}; out = []
    def add(tag, src, kind, args='', smooth=False, **edit):
        n = 3 if src in F3 else 4; s = (F3 if n == 3 else F4)[src]; fr, v = s['frag'], s['vert3']
        if smooth: fr, v = SMOOTH(fr), SMOOTH(v)
        out.append(dict(s, name='f_x' + tag + '_' + src[2:], fam='f5_' + kind.split('.')[0], frag=fr, vert3=v, args=s['args'] + args, attrs={}, held=False, old=None, why='position', target=16,
                        pred=dict(edit, kind=kind, base='learn%d/out/%s' % (n, src), **(dict(smooth=1) if smooth else {})) if kind != 'open' else None))
    BL = ' blend=3'
    # 1. the programs the compiler emits, or would emit once this holds: moved colour, colour x block, h * sample, colour x sample x block
    for x in ('cb_v0', 'cb_v64', 'cb_h8', 'cb_h24', 'cb_h40', 'cb_hxw', 'cb_h1', 'cb_f1', 'cb_vsw', 'pc_aa80', 'pc_ra80', 'pc_aa_1', 'pc_ra_1', 'pc_aa_h', 'pc_ra_h', 'pc_0ra', 'pc_0aa', 'cl_v'): add('b', 'f_' + x, 'saturate', BL, sat=1)
    for x in ('p0raf_k', 'p0aaf_k', 'p1raf_k', 'p1aaf_k', 'p1f_k', 'p1h_k', 'u_h4s'): add('b', 'f_' + x, 'saturate', BL, sat=1)
    for x in ('cb_v64', 'cb_h24', 'pc_aa32', 'pc_ra32'): add('bs', 'f_' + x, 'saturate', BL, smooth=True, sat=1)
    for x in ('p0raf_same', 'p0aaf_same', 'p0rah_same', 'p0aah_same', 'p0rrh_same', 'p1_same'): add('bs', 'f_' + x, 'saturate', BL, smooth=True, sat=1)
    # 2. the same rule on arithmetic it was not read from
    for x in ('m_fma', 'm_dot4u', 'm_maxk', 'm_one_m', 'c_gtu', 'c_gt0', 'u_uint8_1', 'u_float16_2', 's_yx_mul', 's_lodu_mul', 's_so_mul', 's_uo_mul', 't_mul', 't_mixk'): add('b', 'f_' + x, 'saturate.general', BL, sat=1)
    for x in ('w_x', 'w_uv', 'w_sxyz', 'w_sa', 'cl_hs', 'cl_hc', 'l_xyz', 'pm_uint'): add('b', 'f_' + x, 'saturate.general', BL, sat=1)
    # 3. a sample moved to the output: another shape when blended (learn4 bl_id, bl_aaaa, cl_id_bl), here with perspective
    for x in ('bl_id', 'bl_aaaa', 'cl_id_bl'): add('s', 'f_' + x, 'moved_sample', smooth=True)
    for x in ('s_kbias_id', 's_nobias_id', 's_so_id'): add('b', 'f_' + x, 'open', BL)
    # 4. three targets (BGRA8, RGBA16F, R32F, the last two not written): the program of the single target, blended and not
    for x in ('cb_h24', 'cb_v64', 'pc_aa32', 'pc_ra32', 'cl_id', 'sw_f'): add('3', 'f_' + x, 'three_targets', ATT3)
    for x in ('p1_same', 'p0raf_same', 'p0aaf_same', 'p0ra_same', 'p0aa_same', 'p0rah_same', 'p0aah_same'): add('3', 'f_' + x, 'three_targets', ATT3)
    for x in ('cb_vbl', 'pc_aa_bl', 'pc_ra_bl', 'bl0raf', 'bl0aaf', 'bl0rah', 'bl0aah', 'bl_id', 'bl_aaaa', 'bl_col', 'cl_id_bl', 'sw_f_bl'): add('3', 'f_' + x, 'three_targets.blended', ATT3)
    # 5. the other 8-bit format
    for x in ('cb_vbl', 'bl0raf', 'bl0aaf', 'bl_id', 'cb_h24', 'cl_id'): out.append(dict((add('8', 'f_' + x, 'rgba8'), out.pop())[1])); out[-1]['args'] = out[-1]['args'].replace('format=bgra8', 'format=rgba8')
    # 6. alpha 1.0 and the swizzled sample, each captured once so far: with perspective, and with three targets
    for x in ('a1_f', 'cl_f1', 'sw_f'): add('s', 'f_' + x, 'repeat', smooth=True)
    for x in ('a1_f', 'cl_f1'): add('3', 'f_' + x, 'repeat', ATT3); add('b', 'f_' + x, 'open', BL + ATT3)
    for x in ('f_u_h4', 'f_p0raf_same', 'f_p1aaf_same'): out.insert(0, dict(F3[x], name='q5_' + x[2:], fam='probe', attrs={}, old='learn3/out/' + x, why='compile-only fragment test', target=0))
    return out


# ------------------------------------------------------------------ round 6, compile only
def frag6():
    """round 6: the refined saturate rule (learn.py refined()). First programs whose unblended capture exists: whole words predicted. Then new
    shaders on both sides of every limit of the rule, each with its unblended twin in the same batch: the rule, frozen by its hash, is applied to
    the captured twin. mv=1: the moved channels are a varying (the rule needs to be told beside a texture sample)"""
    V, G3 = fvert(); F3, F4 = {x['name']: x for x in frag3()}, {x['name']: x for x in frag4()}; out = []; BL = ' blend=3'
    def old(tag, src, kind, args='', **edit):
        n = 3 if src in F3 else 4; s = (F3 if n == 3 else F4)[src]
        out.append(dict(s, name='f_' + tag + '_' + src[2:], fam='f6_' + kind.split('.')[0], args=s['args'] + args, attrs={}, held=False, old=None, why='position', target=17, pred=dict(edit, kind=kind, base='learn%d/out/%s' % (n, src))))
    def new(name, kind, body, decl='', args='', pre='', mv=0, smooth=False):
        fr = FHEAD + decl + VARY % ('noperspective', 'noperspective', '') + 'layout(location = 0) out vec4 o;\nvoid main() {\n%s  o = %s;\n}\n' % (pre, body)
        for b in ('', BL):
            out.append(dict(name='f_y%s%s' % (name, '_bl' if b else ''), kind='f', fam='f6_' + kind, frag=SMOOTH(fr) if smooth else fr, vert3=SMOOTH(V) if smooth else V, args=('format=bgra8 ' + args).strip() + b, vars={}, attrs={}, held=False,
                            pred=None, twin=dict(of='f_y' + name, kind='refined.' + kind, mv=mv) if b else None, why='position', target=17))
    U = lambda *f: G3.ubo(list(f)); TU, S = TARG + ' ' + UARG, '  vec4 s = %s;\n' % S0; H = U((32, 'vec4', 'h')); T = TEXD + U2 + H
    # 1. captured unblended, never blended: the shapes iOS blends most (dither, rounded shapes, colour with a moved alpha), then everything else
    # (a texture channel moved to all outputs, s.aaaa, is known not to follow the rule: bl_aaaa; it is here to be read, not predicted)
    for x in ('n1', 'n2', 'n3', 'n4c', 'r1', 'r2', 'r_ds', 'pm_uint8', 'pm_uint16'): old('z', 'f_' + x, 'refined.ios', BL, refined={})
    for x in ('p1f_same', 'p1h_same', 'p1v_same', 'm_div', 'm_divm'): old('z', 'f_' + x, 'refined.moved', BL, refined=dict(mv=1))
    for x in ('r0', 'cl_h1', 'm_nrm'): old('z', 'f_' + x, 'refined.const', BL, refined={})
    old('z', 'f_cl_aaaa', 'open', BL); out[-1]['pred'] = None
    for x in ('p1ra_same', 'p1aa_same', 'c_step', 'c_smooth', 'd_aa', 'd_aal', 'd_fwx', 'm_clampu', 'u_mcol', 'u_uint16_0', 'u_flag_uint', 's_kbias_mul', 's_nobias_mul', 's_cl_mul', 't_add', 't_mask', 't_over', 't_mix3',
              'tv2', 'tv5', 'w_s2c', 'w_su', 'w_xyz', 'w_ux'): old('z', 'f_' + x, 'refined.wide', BL, refined={})
    # 2. the one-channel shape of the compiler with a float h, and two targets instead of three
    for sm in (False, True):
        z = '_sm' if sm else ''; new('rrf' + z, 'rrr', 'vec4(s.rrr * u.h.x, s.r)', T, TU, S, smooth=sm); new('rrrr' + z, 'open', 's.rrrr', TEXD + U2, TU, S, smooth=sm); out[-1]['twin'] = None
    A2 = ' natt=2 attfmts=rgba16f trmask=2 c0only=1'
    for x in ('cl_id', 'cl_f1', 'a1_f', 'p1_same', 'p0ra_same', 'bl0aaf', 'bl0raf', 'bl_col', 'cb_vbl', 'pc_aa_bl', 'sw_f_bl'): old('2', 'f_' + x, 'two_targets', A2)
    # 3. limit: "already in 0..1". Inside: clamped values, copied or not; outside: other bounds, arithmetic on clamped values
    C = lambda x, lo='0.0', hi='1.0': 'clamp(%s, %s, %s)' % (x, lo, hi)
    for n, e in (('sat', C('col.a * u.h.x')), ('sat2', C('col.a * u.h.x', hi='2.0')), ('sathalf', C('col.a * u.h.x', hi='0.5')), ('satneg', C('col.a * u.h.x', '-1.0')), ('min1', 'min(col.a * u.h.x, 1.0)'), ('max0', 'max(col.a * u.h.x, 0.0)'),
                 ('satmul', C('col.a * u.h.x') + ' * ' + C('col.r + u.h.y')), ('satinv', '1.0 - ' + C('col.a * u.h.x')), ('fract', 'fract(col.a * u.h.x)'), ('step', 'step(u.h.x, col.a)')):
        new('a_' + n, 'range', 'vec4(col.rgb * u.h.y, %s)' % e, H, 'ubo=1 need16=1')
    new('c_all', 'range', 'clamp(col * u.h, 0.0, 1.0)', H, 'ubo=1 need16=1'); new('c_used', 'range', 'vec4(col.rgb * a, a)', H, 'ubo=1 need16=1', pre='  float a = %s;\n' % C('col.a * u.h.x')); new('c_smp', 'range', 'clamp(s * u.h, 0.0, 1.0)', T, TU, S)
    # 4. limit: what is moved. A varying is not saturated, a sample is; both in one program; a uniform
    new('m_va', 'moved', 'vec4(s.rgb * u.h.x, col.a)', T, TU, S, mv=1); new('m_sa', 'moved', 'vec4(col.rgb * u.h.x, s.a)', T, TU, S); new('m_vr', 'moved', 'vec4(col.r, s.gb * u.h.x, s.a * u.h.y)', T, TU, S, mv=1)
    new('m_v3', 'moved', 'vec4(col.rgb, col.a * u.h.x)', H, 'ubo=1 need16=1', mv=1); new('m_ua', 'moved', 'vec4(col.rgb * u.h.x, u.h.w)', H, 'ubo=1 need16=1'); new('m_uas', 'moved', 'vec4(s.rgb * u.h.x, u.h.w)', T, TU, S)
    new('m_uv', 'moved', 'vec4(col.rg * u.h.x, uv.x, col.a)', H, 'ubo=1 need16=1', mv=1); new('m_neg', 'moved', 'vec4(col.rgb * u.h.x, -col.a)', H, 'ubo=1 need16=1')
    # 5. limit: constants. Alpha 1.0 turns blending off, another constant does not, 1.0 in colour does not
    for n, e in (('1', 'vec4(col.rgb * u.h.x, 1.0)'), ('05', 'vec4(col.rgb * u.h.x, 0.5)'), ('0', 'vec4(col.rgb * u.h.x, 0.0)'), ('2', 'vec4(col.rgb * u.h.x, 2.0)'), ('r1', 'vec4(1.0, col.gb * u.h.x, col.a * u.h.y)'), ('rgb1', 'vec4(1.0, 1.0, 1.0, col.a * u.h.y)')):
        new('k_' + n, 'const', e, H, 'ubo=1 need16=1')
    # 6. limit: one value on all four outputs, against two or three equal ones, and a value that is clamped anyway
    for n, e in (('mul4', 'vec4(col.x * u.h.x)'), ('add4', 'vec4(col.x + u.h.x)'), ('max4', 'vec4(max(col.x, u.h.x))'), ('sat4', 'vec4(clamp(col.x * u.h.x, 0.0, 1.0))'), ('mul22', 'vec4(vec2(col.x * u.h.x), vec2(col.y * u.h.y))'),
                 ('mul3', 'vec4(vec3(col.x * u.h.x), col.a * u.h.y)'), ('mul3k', 'vec4(vec3(col.x * u.h.x), 0.5)'), ('smp4', None)):
        new('s_' + n, 'splat', e or 'vec4(s.g * u.h.x)', T if e is None else H, TU if e is None else 'ubo=1 need16=1', S if e is None else '')
    for x in ('f_bl0aaf', 'f_p1f_same', 'f_cb_vbl'): z = F4.get(x) or F3[x]; out.insert(0, dict(z, name='q6_' + x[2:], fam='probe', attrs={}, pred=None, old='learn%d/out/%s' % (4 if x in F4 else 3, x), why='compile-only fragment test', target=0))
    return out


# ------------------------------------------------------------------ round 7, compile only
SHAPES7 = ('learn3 p1_same u_h4 p0raf_same p0aaf_same p0ra_same learn4 cb_v64 cb_vbl bl0raf bl0aaf bl_id bl_col cl_id cl_id_bl sw_f sw_f_bl a1_f cl_f1 pc_aa32 pc_ra32 pc_aa_bl pc_ra_bl '
           'learn5 xs_bl_id xs_cl_id_bl xs_sw_f learn6 yrrf yrrf_bl')


def frag7():
    """round 7: colour 0's tile word. Every program shape the compiler gives out, with the pass made as iOS's runtime makes it (dyn=1): colour 0 at tile word 2
    with RGBA16F behind it (two targets) and with RGBA16F and R32F (three). Predicted: the captured program with bit 18 of the write word set and nothing else,
    compared without a mask. And with colour 0 alone, where the word stays 0: nothing changes. Two shaders with word 4 to be read"""
    F = {3: {x['name']: x for x in frag3()}, 4: {x['name']: x for x in frag4()}, 5: {x['name']: x for x in frag5()}, 6: {x['name']: x for x in frag6()}}; out = []; n = 0
    def add(tag, src, kind, args, **edit):
        s = F[n]['f_' + src]; out.append(dict(s, name='f_%s_%s' % (tag, src), fam='f7_' + kind.split('.')[-1], args=s['args'] + args + ' dyn=1', attrs={}, held=False, old=None, twin=None, why='position', target=18,
                                              pred=dict(edit, kind=kind, base='learn%d/out/f_%s' % (n, src)) if kind != 'open' else None))
    for w in SHAPES7.split():
        if w[:5] == 'learn': n = int(w[5:]); continue
        add('t2', w, 'exact.tile2', ' natt=2 attfmts=rgba16f c0only=1', tile=2); add('t3', w, 'exact.tile2', ' natt=3 attfmts=rgba16f,r32f c0only=1', tile=2)
        if w in ('p1_same', 'p0raf_same', 'cb_vbl', 'bl0aaf', 'cl_id', 'pc_aa_bl'): add('t1', w, 'exact.tile0', '')
        if w in ('p1_same', 'bl0raf'): add('t4', w, 'open', ' natt=3 attfmts=rgba16f,rgba16f c0only=1')
    for x in ('p1_same', 'p0raf_same'): out.insert(0, dict(F[3]['f_' + x], name='q7_' + x, fam='probe', attrs={}, pred=None, old='learn3/out/f_' + x, why='compile-only fragment test', target=0))
    return out


# ------------------------------------------------------------------ round 8, compile only
def frag8():
    """round 8: what the largest iOS shaders need (SOLVER-NOTES, "Which capability unlocks how much"). Own GLSL.
    1. captured programs at iOS's tile words, predicted whole: colour 0 read in place and written at word 2, the dither, premultiply by a factor
    2. path coverage as iOS's pipelines have it: colour 2 alone written, added; the blit that reads colour 2 in place. One step more each
    3. RGBA16F as colour 0, and colour 1 alone written
    4. arithmetic, for the bits no field explains yet: each operation to an output, to a temporary read later, with constants, in f32 and in half; many live values"""
    V, G3 = fvert(); F3, F4 = {x['name']: x for x in frag3()}, {x['name']: x for x in frag4()}; out = []
    D1, D2 = ' natt=3 attfmts=rgba16f,r32f dyn=1', ' natt=3 attfmts=rgba16f,r32f inatt=1 inattk=%d dyn=2'
    IA = 'natt=3 attfmts=rgba16f,r32f trmask=6 inatt=1 inattk=0 '
    def old(tag, src, kind, args, drop='', **edit):
        n = 3 if src in F3 else 4; s = (F3 if n == 3 else F4)[src]; assert drop in s['args']
        out.append(dict(s, name='f_%s_%s' % (tag, src[2:]), fam='f8_' + kind.split('.')[-1], args=(s['args'].replace(drop, '') + args).replace('  ', ' '), attrs={}, held=False, old=None, twin=None, why='position', target=19,
                        pred=dict(edit, kind=kind, base='learn%d/out/%s' % (n, src))))
    def new(name, fam, body, decl='', args='', pre='', smooth=False, flat=False, outd=None, f0='bgra8'):
        fr = FHEAD + decl + VARY % ('noperspective', 'noperspective', '') + (outd or 'layout(location = 0) out vec4 o;\n') + 'void main() {\n%s  %s;\n}\n' % (pre, body if outd else 'o = ' + body); vt = V
        if smooth: fr, vt = SMOOTH(fr), SMOOTH(V)
        if flat: fr, vt = [re.sub(r'(layout\(location = 1\) )noperspective ', r'\1flat ', x) for x in (fr, vt)]; assert 'flat' in fr and 'flat' in vt
        out.append(dict(name='f_' + name, kind='f', fam='f8_' + fam, frag=fr, vert3=vt, args=('format=%s %s' % (f0, args)).strip(), vars={}, attrs={}, held=False, pred=None, twin=None, why='position', target=19))
    U = lambda *f: G3.ubo(list(f)); TU, S = TARG + ' ' + UARG, '  vec4 s = %s;\n' % S0; H = U((32, 'vec4', 'h')); HA = 'ubo=1 need16=1'

    # 1. whole programs predicted
    # (the read word has two forms; the tile field is known for the one without a live varying, 802008ac. The others are captured to be read)
    for x in ['i_' + k for k in ('mulu', 'unp', 'dot', 'swz')] + ['t1', 't2', 't3', 'l0', 'l1', 'l2']: old('r2', 'f_' + x, 'exact.read2', D2 % 0 + ' c0only=1', IA, tile=2, read=2)
    for x in ('i_mulv', 'i_addv', 'i_over', 't4', 't5', 't6', 't7', 't8', 't8c', 'ts', 'tso'): old('ro', 'f_' + x, 'open', D2 % 0 + ' c0only=1', IA); out[-1]['pred'] = None
    for x in ('n0', 'n0i', 'n1', 'n2', 'n3', 'n4', 'n4_bl', 'n4c'): old('t3', 'f_' + x, 'exact.dither2', D1 + ' c0only=1', tile=2)
    for x in ('pm_mad', 'pm_mad_bl'):
        old('t3', 'f_' + x, 'exact.premul2', D1 + ' c0only=1', tile=2); old('t2', 'f_' + x, 'exact.premul2', ' natt=2 attfmts=rgba16f dyn=1 c0only=1', tile=2)

    # 2. paths. The varyings have perspective, one coverage value goes to colour 2
    O2 = 'layout(location = 2) out float c;\n'; Y = '  float lo = max(gl_FragCoord.y, col.x), hi = min(gl_FragCoord.y + 1.0, col.y);\n'; SAT = 'clamp(%s, 0.0, 1.0)'
    P0 = '  vec2 p0 = col.xy, dv = col.zw; float p1y = uv.x, w = uv.y;\n  float y0 = max(gl_FragCoord.y, p0.y), y1 = min(gl_FragCoord.y + 1.0, p1y);\n  float x0 = gl_FragCoord.x - p0.x, x1 = gl_FragCoord.x + 1.0 - p0.x, dy = y0 - p0.y;\n  float h = clamp(y1 - y0, 0.0, 1.0);\n'
    P1 = '  float a = min(clamp(dv.y * x1 - dy, 0.0, 1.0), h), b = min(clamp(dv.y * x0 - dy, 0.0, 1.0), h);\n  float m = dv.x > 0.0 ? b + a : h * 2.0 - (b + a);\n'
    P2 = '  float r0 = clamp(x1 - dy * dv.x, 0.0, 1.0), r1 = clamp(x1 - (y1 - p0.y) * dv.x, 0.0, 1.0);\n'
    J = [('clear', '', 'c = 0.0'), ('one', '', 'c = 1.0'), ('v', '', 'c = col.z'), ('y', '', 'c = gl_FragCoord.y * col.z'), ('x', '', 'c = gl_FragCoord.x * col.z'), ('span', Y, 'c = hi - lo'), ('rect0', Y, 'c = ' + SAT % 'hi - lo'), ('rect', Y, 'c = %s * col.z' % (SAT % 'hi - lo')),
         ('rectx', Y.replace('FragCoord.y', 'FragCoord.x'), 'c = %s * col.z' % (SAT % 'hi - lo')), ('cub0', P0, 'c = h * w'), ('cub1', P0 + P1, 'c = m * w'), ('cub2', P0 + P2, 'c = min(r0, r1) * h + abs(r0 - r1)'), ('cub', P0 + P1 + P2, 'c = (min(r0, r1) * h + m * 0.5 * abs(r0 - r1)) * w')]
    for n, pre, e in J:
        for t, a in (('1', D1 + ' tgt=1'), ('2', D1 + ' tgt=2')) + ((('p', ' natt=3 attfmts=rgba16f,r32f tgt=2'),) if n in ('clear', 'rect', 'cub') else ()): new('pa%s_%s' % (t, n), 'path', e, '', a, pre, smooth=True, outd=O2)
    IP = 'layout(input_attachment_index = %d, set = 0, binding = 2) uniform subpassInput ip;\n'; O3 = 'layout(location = 0) out vec4 o;\nlayout(location = 1) out vec4 o1;\nlayout(location = 2) out float c;\n'
    CV = '  float k = clamp(abs(subpassLoad(ip).x), 0.0, 1.0);\n'; K1 = U((0, 'float', 'g'))
    B = [('0', 'o = vec4(k); c = 0.0', '', ''), ('1', 'o = col * k; c = 0.0', '', ''), ('2', 'vec4 q = col * k; o = vec4(q.rgb * u.g, q.a); c = 0.0', K1, HA), ('3', 'vec4 q = col * k; o = vec4(q.rgb * u.g, q.a); o1 = q; c = 0.0', K1, HA)]
    for n, e, d, a in B:
        for v, kw in (('f', dict(flat=True)), ('n', {})): new('pb%s_%s' % (v, n), 'blit', e, IP % 2 + d, (a + D2 % 2 + ' tgt=3').strip(), CV, outd=O3 if n == '3' else O3.replace('layout(location = 1) out vec4 o1;\n', ''), **kw)
    new('pbp_3', 'blit', B[3][1], IP % 0 + K1, HA + ' natt=3 attfmts=rgba16f,r32f inatt=1 inattk=2 tgt=3', CV, flat=True, outd=O3)

    # 3. the same moved colour, product, sample and constant to RGBA16F: as colour 0 with another behind it, and as colour 1 alone
    O1 = 'layout(location = 1) out vec4 o;\n'
    for n, e, d, a, pre in (('col', 'col', '', '', ''), ('mul', 'col * u.h', H, HA, ''), ('smp', 's', TEXD + U2, TU, S), ('zero', 'vec4(0.0)', '', '', ''), ('k', 'vec4(0.25, 0.5, 0.75, 1.0)', '', '', '')):
        new('h0_' + n, 'rgba16f', e, d, a + ' natt=2 attfmts=rgba16f f016=1 dyn=1 c0only=1', pre); new('h1_' + n, 'colour1', 'o = ' + e, d, a + D1 + ' tgt=4', pre, outd=O1)
    new('h1b_col', 'colour1', 'o = col', '', D1 + ' tgt=5', outd=O1); new('h1_2', 'colour1', 'o = col', '', ' natt=2 attfmts=rgba16f dyn=1 tgt=4', outd=O1)

    # 4. arithmetic. a: varying, b: uniform, c: another uniform
    OPS = [('mul', '{a} * {b}'), ('add', '{a} + {b}'), ('sub', '{a} - {b}'), ('rsub', '{b} - {a}'), ('max', 'max({a}, {b})'), ('min', 'min({a}, {b})'), ('fma', '{a} * {b} + {c}'), ('div', '{a} / {b}'), ('rdiv', '{b} / {a}'), ('abs', 'abs({a}) * {b}'), ('neg', '-{a} * {b}'),
           ('sat', 'clamp({a} * {b}, {T}(0.0), {T}(1.0))'), ('lt', 'mix({c}, {b}, lessThan({a}, {b}))'), ('le', 'mix({c}, {a}, lessThanEqual({a}, {b}))'), ('eq', 'mix({c}, {a}, equal({a}, {b}))'), ('mix', 'mix({a}, {b}, {c})'), ('floor', 'floor({a} * {b})'), ('fract', 'fract({a} * {b})'), ('sqrt', 'sqrt({a})'), ('rsq', 'inversesqrt({a})')]
    HC = U((32, 'vec4', 'h'), (48, 'vec4', 'g')); HH = U((32, 'f16vec4', 'h'), (40, 'f16vec4', 'g'))
    for n, e in OPS:
        for ty, d, z in (('vec4', HC, ''), ('f16vec4', HH, 'h')):
            f = dict(a='col' if not z else 'x', b='u.h', c='u.g', T=ty); x = e.format(**f); pre = '  f16vec4 x = f16vec4(col);\n' if z else ''; w = (lambda q: q) if not z else (lambda q: 'vec4(%s)' % q)
            new('ar%s_%s' % (z, n), 'arith', w(x), d, HA, pre)                                                    # straight to the output
            new('at%s_%s' % (z, n), 'arith', w('r * r.wzyx + r.yzwx'), d, HA, pre + '  %s r = %s;\n' % (ty, x))      # each result read three times, by other channels
        new('ak_' + n, 'arith', e.format(a='col', b='vec4(0.5, 2.0, 0.25, 3.0)', c='vec4(0.1)', T='vec4'), '', '')
        new('av_' + n, 'arith', e.format(a='col', b='uv.xyxy', c='col.wzyx', T='vec4'), '', '')
    for N in (5, 6, 7, 8, 10, 12, 16):                                                                       # N values alive at once
        for ty, d, z in (('float', HC, ''), ('float16_t', HH, 'h')):
            C = 'xyzw'; pre = '  %s x = %s(col);\n' % (('vec4', 'vec4') if not z else ('f16vec4', 'f16vec4')) + ''.join('  %s r%d = x.%s * u.h.%s + u.g.%s;\n' % (ty, k, C[k % 4], C[k // 4], C[(k + k // 4) % 4]) for k in range(N))
            new('al%s_%d' % (z, N), 'live', 'vec4(%s)' % ', '.join(' + '.join('r%d * r%d' % (k, N - 1 - k) for k in range(N) if k % 4 == q) if N > 4 + q else 'r%d' % q for q in range(4)), d, HA, pre)
    L = [('and', 'a.x > 0.0 && a.x < 1.0'), ('or', 'a.x > u.h.x || a.y > u.h.x'), ('or3', 'a.x > a.w || a.y > a.w || a.z > a.w'), ('andn', 'a.x > 0.0 && !(a.y > 0.5)'), ('u', '(uint(a.x * 255.0) & 1u) != 0u'), ('m', 'max(max(a.x, a.y), a.z) > u.h.y')]
    for n, e in L: new('lo_' + n, 'logic', '(%s) ? a * u.h : u.g' % e, HC, HA, '  vec4 a = col;\n'); new('ls_' + n, 'logic', '(%s) ? a * u.h : u.g' % e, TEXD + U2 + HC, TU, S.replace('vec4 s', 'vec4 a'))
    for n, e in (('u2f', 'vec4(vec2(uvec2(gl_FragCoord.xy)), 0.0, 1.0)'), ('u2fd', 'vec4(vec2(uvec2(gl_FragCoord.xy)) / 64.0, 0.0, 1.0)'), ('u2fm', 'vec4(vec2(uvec2(gl_FragCoord.xy)) * u.h.xy, col.xy)'), ('f2u', 'vec4(uvec4(col * 255.0)) * u.h'), ('f2i', 'vec4(ivec4(col * 255.0)) * u.h'), ('pos', 'gl_FragCoord * u.h')): new('cv_' + n, 'convert', e, H, HA)
    # controls: three captures of learn4 and learn7's harness, compiled again
    for x in ('f_t8', 'f_n4_bl', 'f_pm_mad'): out.insert(0, dict(F4[x], name='q8_' + x[2:], fam='probe', attrs={}, pred=None, old='learn4/out/' + x, why='compile-only fragment test', target=0))
    return out


# ------------------------------------------------------------------ compile + check
def compile_all(S, out, vert=None, jobs=6):
    """glslc + spirv-val + the opcode check of alu_gen.ops (the intended operation is there); -> list of failures"""
    import paths
    G = paths.glslc(); val, dis = AG.tool('spirv-val'), AG.tool('spirv-dis'); os.makedirs(out + '/spv', exist_ok=True); os.makedirs(out + '/src', exist_ok=True)
    def sh(*a): return subprocess.run(a, capture_output=True, text=True)
    def go(s):
        if s['kind'] in 'gvpf':
            d = '%s/tex/%s' % (out, s['name']); os.makedirs(d, exist_ok=True); bad = ''
            for fn, src, st in (('tri_vb.vert' if s.get('vert') else 'tri.vert', s.get('vert') or s.get('vert3') or vert, 'vert'), ('tri.frag', s.get('frag') or VFRAG, 'frag')):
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
