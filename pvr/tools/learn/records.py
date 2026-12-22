"""Labelled ALU groups from the captures on disk -> records for fit.py. Reads vendor dumps at run time, stores none.

Compute sets (ISA-ALU, FLT, FLOW notes): shell r_k -> store, one expression. Registers come from the store map
(flt_lib.parts / regs_of), i.e. through the hand-decoded store data field: a dependency, stated in every report.
Vertex sets (cap8, cap13): isolated groups; operands from the GLSL labels in spec.json, the shared-register map of the
DMA (valu.shmap) and the fetch rule V1' (TARGET4-NOTES 10).
A program is left out only for one of the reasons in SKIP, decided without looking at any field, and is counted."""
import json, os, sys
from collections import Counter
T = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
sys.path.insert(0, T)
import alu_lib as L, flt_lib as FL  # noqa: E402
import norm  # noqa: E402

PVRSP = os.environ.get('PVRSP', '/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17')
COMPUTE = [('alu/spv', 'alu/out'), ('alu/spv_sv', 'alu/out_sv'), ('flt/spv', 'flt/out'), ('flt2/fit/spv', 'flt2/fit/out'),
           ('flt2/blind/spv', 'flt2/blind/out')]
SKIP = {'renamed': 'the vendor added move groups (more op groups than the expression needs): registers are not the store map',
        'nodump': 'no program found in the dump', 'nolabel': 'family has no operand labels'}

# family -> list of (role op, slot labels) per op group; hi/lo = higher/lower register of the first two sources.
# Slot order as in ISA-FRAG-NOTES 3.3 / FLT-NOTES 5.2; it is a hypothesis that every capture must confirm.
def hl(q): return max(q[0], q[1]), min(q[0], q[1])


def label(s, q):
    """spec entry + source registers -> [(op, {slot: reg or 'K:v'}, attrs)] per op group, or None"""
    f = s['fam']; K = s.get('const'); k = lambda v: 'K:%g' % abs(v)
    if f in ('fadd', 'fadd16') or f == 'ctl' and len(q) == 2: h, l = hl(q); return [('add', dict(A=h, C=l), {})]
    if f == 'fsub': h, l = hl(q); return [('add', dict(A=h, C=l), {'negA' if q[1] == h else 'negC': 1})]
    if f == 'fnadd': h, l = hl(q); return [('add', dict(A=h, C=l), {'negA' if q[0] == h else 'negC': 1})]
    if f == 'faadd': h, l = hl(q); return [('add', dict(A=h, C=l), {'absA' if q[0] == h else 'absC': 1})]
    if f in ('fmin', 'fmax'): h, l = hl(q); return [(f[1:], dict(A=h, C=l), {})]
    if f in ('fmul', 'fmul16'): h, l = hl(q); return [('mul', dict(A=h, B=l), {})]
    if f == 'fnmul': return [('mul', dict(A=q[0], B=q[1]), {'negA': 1})]      # (-a) * b keeps the source order
    if f in ('fma', 'fmac', 'fma16'): h, l = hl(q); return [('fma', dict(A=h, B=l, C=q[2]), {})]
    if f == 'fneg' or f == 'fmulk' and K == -1.0: return [('mov', dict(C=q[0]), {'negC': 1})]
    if f == 'fabs': return [('mov', dict(C=q[0]), {'absC': 1})]
    if f in ('fsat', 'sat'): return [('mov', dict(C=q[0]), {'sat': 1})]
    if f in ('ffloor', 'floor'): return [('mov', dict(C=q[0]), {'round': 'floor'})]
    if f in ('ffract', 'fract'): return [('fract', dict(A=q[0]), {})]
    if f == 'fmulk': return [('mul', dict(A=k(K), B=q[0]), {'negA': 1} if K < 0 else {})]
    if f == 'faddk': return [('add', dict(A=k(K), C=q[0]), {'negA': 1} if K < 0 else {})]
    if f in ('u2f', 'i2f', 'f2u', 'f2i'): return [(f, dict(A=q[0]), {})]
    if f == 'hpack': return [('mov', dict(C=q[0]), {'tD': 'lo'}), ('mov', dict(C=q[1]), {'tD': 'hi'})]
    if f == 'hunpack': return [('add', dict(A=q[0], C=q[0]), {'tA': 'hi', 'tC': 'lo'})]
    if s['name'] in ('selk_kf05', 'selk_kf3', 'selk_kf7'): return [('cmp', dict(A=q[0], C=k(K)), {'cond': 'lt'}), ('sel', dict(A=q[2], C=q[1]), {})]
    if f in ('fsel', 'sel', 'fcond', 'fcmp'):
        c = s.get('cond') or (f == 'fcmp' and s['name'][5:]) or 'lt'
        return [('cmp', dict(A=q[0], C=q[1]), {'cond': c}), ('sel', dict(A=q[3], C=q[2]), {})]
    return None


INT = {'iadd': 'add', 'iadd16': 'add', 'isub': 'add', 'imul': 'mul', 'imad': 'mad'}


def label_int(s, q):
    f = s['fam']
    if f not in INT: return None
    h, l = hl(q); # integer groups: smaller register first; C = the add's first slot, which is the addend slot of mad
    lab = dict(C=l, B=h) if INT[f] == 'add' else dict(A=l, B=h)
    if f == 'imad': lab['C'] = q[2]
    at = {}
    if f == 'isub': at = {'negC' if q[1] == l else 'negB': 1}
    return [(INT[f], lab, at)]


def w0(x): return int.from_bytes(bytes.fromhex(x.split()[0]), 'little')


def ctx(shell, nst, i, reads, lastregs):
    """scheduling neighbourhood of op group i (not operands):
    next store.b    word 0 bit b of the store right after it (last op group only)
    wait            this group is the one just before the first user (op group or store) of the last load's registers,
                    when there are two loads and the last load has word 0 bit 11 set (its other form, bit 12, has no
                    ALU group waiting). If the user follows the load directly no ALU group carries it."""
    ld, st = shell[:-nst], shell[-nst]; n = len(reads)
    need = next((k for k, q in enumerate(reads) if q & lastregs), n) if len(ld) > 1 else -1
    out = {'next store.%d' % b: int(i == n - 1 and w0(st) >> b & 1) for b in range(8, 32)}
    out['wait'] = int(i == need - 1 and w0(ld[-1]) >> 11 & 1)
    return out


def last_load(shell, nst, N, m, srcs, rr):
    """registers filled by the last of two loads. m is dead, so the loads are r_0..r_m-1 and r_m+1..r_N-1 in either
    order; which one is last is read from its word count (dis field CNT). m and N-1-m are never equal."""
    ld = shell[:-nst]
    if m in srcs or len(ld) != 2: return set()
    c = L.get(sum(int.from_bytes(bytes.fromhex(x), 'little') << 32 * j for j, x in enumerate(ld[-1].split())), L.CNT)
    if c not in (m, N - 1 - m): return set()
    return {rr[k] for k in (range(m) if c == m else range(m + 1, N))}


def rec(name, g, op, slots, attrs, dst, cx, setn, regkind='R'):
    attrs = dict(attrs); c = norm.cls(g); b = norm.norm(g, c)
    if b is None: return None
    num, src = {}, {}
    if dst is not None: num['D'] = dst; src['D'] = 'R'
    for x, v in slots.items():
        if isinstance(v, tuple): src[x], num[x] = v[0], v[1]
        elif isinstance(v, str): src[x] = v
        else: num[x] = v; src[x] = regkind
    ty = {x: attrs.pop('t' + x) for x in 'ABC' if 't' + x in attrs}        # f16 operand: part of the slot's descriptor
    for x, y in ty.items(): src[x] += '.' + y
    cat = {'op': op, 'negA': 0, 'negB': 0, 'negC': 0, 'absA': 0, 'absB': 0, 'absC': 0, 'sat': 0, 'round': '-', 'cond': '-',
           'tD': 'f32'}; cat.update(attrs)
    cat['opcond'] = op if cat['cond'] == '-' else op + '.' + cat['cond']
    for x in 'ABC': cat['k' + x] = src.get(x, 'none').split(':')[0].split('.')[0]
    cat['anyR'] = int('R' in [cat['k' + x] for x in 'ABC'])                 # vertex: some operand is an attribute register
    return dict(name=name, words=tuple(w for w in g), bits=b, num=num, src=src, cat=cat, ctx=cx, set=setn, cls=c)


def compute(kind='float', sets=None):
    """-> records, Counter of programs left out by reason"""
    R, skip = [], Counter()
    for spv, out in sets or COMPUTE:
        sp = os.path.join(PVRSP, spv, 'spec.json')
        if not os.path.exists(sp): continue
        for s in json.load(open(sp)):
            p = os.path.join(PVRSP, out, s['name'] + '.bin')
            if s['fam'] == 'base' or not os.path.exists(p): continue
            c, _ = FL.program(p)
            if not c: skip['nodump'] += 1; continue
            ops, shell, st, g = FL.parts(c, s.get('n', 8)); rr = FL.regs_of(st)
            if s.get('m') is None or not s.get('srcs') or max([s['m']] + s['srcs']) >= len(rr): skip['nolabel'] += 1; continue
            q = [rr[k] for k in s['srcs']]
            lab = label(s, q) if kind == 'float' else label_int(s, q)
            if not lab: skip['nolabel'] += 1; continue
            if len(ops) != len(lab): skip['renamed'] += 1; continue
            reads = [{v for x, v in sl.items() if isinstance(v, int)} for _, sl, _ in lab]
            ll = last_load(shell, len(st), s.get('n', 8), s['m'], s['srcs'], rr)
            for i, (o, (op, sl, at)) in enumerate(zip(ops, lab)):
                r = rec(s['name'] + ('#%d' % i if len(lab) > 1 else ''), o, op, sl, at, None if op == 'cmp' else rr[s['m']], ctx(shell, len(st), i, reads, ll),
                        out.split('/')[0] + ('/blind' if 'blind' in out else ''))
                if r is None: skip['noform'] += 1; continue
                r['held'] = bool(s.get('holdout')) or 'blind' in out; R.append(r)
    return R, skip


# ------------------------------------------------------------------ batches written by gen.py
WHOLE = ('br', 'ld16_f', 'ld16_u')


CVT = ('u2f', 'i2f', 'f2u', 'f2i')
def pool(op): return 'cvt' if op in CVT else 'float'


def hypo(s):
    """records a labelled spec would give (bits 0, no context): used to ask the model what it can predict"""
    out = []
    for i, (op, sl, at, dd) in enumerate(s['labels'] or []):
        r = rec(s['name'] + ('#%d' % i if len(s['labels']) > 1 else ''), (0x80000003,), op, sl, at, dd, {}, 'hypo'); out.append(r)
    return out


def learn(d):
    """captures of a learn batch directory -> (labelled records, positional programs, Counter of left-out programs).
    Labelled: the spec names the op group(s) and their slots by GLSL register; a program with another number of op groups
    is kept as positional only (its label does not apply), never dropped silently."""
    R, pos, skip = [], [], Counter()
    for s in json.load(open(os.path.join(d, 'spec.json'))):
        if s['kind'] == 'g':
            p = os.path.join(d, 'out', s['name'] + '.va.ta3d')
            if not os.path.exists(p): skip['no dump'] += 1; continue
            import intr
            x = intr.load(p); pos.append(dict(name=s['name'], fam=s['fam'], vars=s['vars'], held=s['held'], groups=[tuple(g) for k in ('perdraw', 'perpixel') for g in x[k]]))
            continue
        p = os.path.join(d, 'out', s['name'] + '.bin')
        if not os.path.exists(p): skip['no dump'] += 1; continue
        c, _ = FL.program(p)
        if not c: skip['nodump'] += 1; continue
        if s['fam'] in WHOLE:                                    # control flow / other loads: every group, by position
            g = L.groups(c); pos.append(dict(name=s['name'], fam=s['fam'], vars=s['vars'], held=s['held'], groups=g, attrs={})); skip['positional only'] += 1; continue
        ops, shell, st, g = FL.parts(c, s['n']); rr = FL.regs_of(st)
        if len(rr) != s['n']: skip['store map'] += 1; continue
        lab = s.get('labels'); v = {k: rr[x] if k in 'DABC' else x for k, x in s['vars'].items()}
        if not lab or not s.get('multi') and len(lab) != len(ops):
            pos.append(dict(name=s['name'], fam=s['fam'], vars=v, held=s['held'], groups=ops, attrs=s.get('attrs', {}))); skip['positional only' if not lab else 'other shape than labelled'] += 1; continue
        ll = last_load(shell, len(st), s['n'], s['m'], s['srcs'], rr) if s['m'] is not None else set()
        lab = [(op, {x: (rr[y] if isinstance(y, int) else y) for x, y in sl.items()}, at, rr[dd] if dd is not None else None) for op, sl, at, dd in lab]
        if s.get('multi'):                                      # one group per output: matched by the decoded destination
            byD = {x[3]: x for x in lab}; seq = []
            for o in ops:
                b = norm.norm(o); dd = None if b is None else sum((b >> p & 1) << i for i, p in enumerate((4, 16, 24, 33)))
                seq.append(byD.pop(dd, None))
        else: seq = lab
        idx = [lab.index(x) if x else 0 for x in seq]
        reads = [{y for y in (x[1].values() if x else ()) if isinstance(y, int)} for x in seq]
        for i, (o, x) in enumerate(zip(ops, seq)):
            if x is None: skip['group without a label'] += 1; continue
            r = rec(s['name'] + ('#%d' % idx[i] if len(lab) > 1 else ''), o, x[0], x[1], x[2], x[3], ctx(shell, len(st), i, reads, ll), 'learn')
            if r is None: skip['no form'] += 1; continue
            r['held'] = s['held']; R.append(r)
    return R, pos, skip


# ------------------------------------------------------------------ vertex: isolated groups
def vertex(sets=('cap8', 'cap13', 'cap8/blind', 'cap13/blind')):
    import valu
    R, skip = [], Counter()
    for d in sets:
        sp = os.path.join(PVRSP, d, 'spec.json')
        if not os.path.exists(sp): continue
        for n, s in sorted(json.load(open(sp)).items()):
            p = os.path.join(PVRSP, d, 'out', n + '.va.ta3d')
            if not isinstance(s, dict) or not s.get('comps') or not os.path.exists(p): continue
            gs = valu.alu(p)
            if len(gs) != 1 or s['fam'] != 'I': skip['not one isolated group'] += 1; continue
            c = s['comps'][0]; sh = valu.shmap(p)
            used = sorted({'xyzw'.index(x[1]) for x in _comps(s['vert'])})
            fetch = {k: 4 + i for i, k in enumerate(used)} if 0 in used else {k: 4 + k for k in used}      # V1'
            ops = [(k, fetch.get(v - 4, v) if k == 'R' and v >= 4 else v) for k, v in valu.operands(c, sh)]
            op = c[0]
            if op in ('mul', 'fma', 'nfma') and all(k != 'R' for k, _ in ops[:2]) and op != 'mul': skip['uniform product moved out'] += 1; continue
            lab = vlabel(op, ops, gs[0])
            if lab is None: skip['CONTRADICTION, no slot order reads back: ' + n] += 1; continue
            sl, at = lab
            r = rec(n, gs[0], {'sub': 'add', 'nfma': 'fma'}.get(op, op), sl, at, None, {}, d)
            r['held'] = 'blind' in d; R.append(r)
    return R, skip


def _comps(src):
    import re
    return re.findall(r'\b(q\.[xyzw])', src.split('void main')[1]) and [(0, m) for m in re.findall(r'\bq\.([xyzw])', src.split('void main')[1])]


AF, BF, CF = (6, 12, 20, 19, 29, 28), (22, 32, 38, 40, 50), (14, 21, 25, 27, 37)


def vlabel(op, ops, g):
    """operand order in the slots: the one whose register numbers the compute-decoded fields read back (None if not unique)"""
    b = norm.norm(g, 'float'); get = lambda f: sum((b >> p & 1) << i for i, p in enumerate(f))
    val = {'A': get(AF), 'B': get(BF), 'C': get(CF)}
    n = {'add': 'AC', 'sub': 'AC', 'mul': 'AB', 'fma': 'ABC', 'nfma': 'ABC'}[op]
    fits = []
    for perm in ((0, 1), (1, 0)):
        o = [ops[i] for i in perm] + ops[2:]
        if all(k == 'K' or v == val[x] for x, (k, v) in zip(n, o)): fits.append((perm, o))
    if len(fits) == 2 and fits[0][1] == fits[1][1]: fits.pop()
    if len(fits) != 1: return None
    perm, o = fits[0]
    sl = {x: ('K:%g' % v if k == 'K' else (k, v)) for x, (k, v) in zip(n, o)}
    at = {}
    if op == 'sub': at['negA' if perm[0] == 1 else 'negC'] = 1
    if op == 'nfma': at['negA'] = 1
    return sl, at
