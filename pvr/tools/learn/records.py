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


def octx(g, shell, st, i, reads, ll):
    """ctx(), plus the last load's own bits for classes other than float / int (conversions wait another way)"""
    cx = ctx(shell, len(st), i, reads, ll)
    if norm.cls(g) in norm.KNOWN: return cx
    return dict(cx, **{'last load.%d' % b: int(w0(shell[-len(st) - 1]) >> b & 1) for b in range(8, 16)}, loads2=int(len(shell) - len(st) > 1))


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
    # the constant of an f16 operation has its own table entry (a half), and a sign of a packed operand has a second bit
    if attrs.get('tD', 'f32') != 'f32':
        for x in 'ABC':
            if src.get(x, '')[:2] == 'K:': src[x] += 'h'
    for x in 'ABC':
        if src.get(x, '')[-3:] == '.x2' and attrs.get('neg' + x): attrs['neg%s2' % x] = 1
    cat = {'op': op, 'negA': 0, 'negB': 0, 'negC': 0, 'negA2': 0, 'negC2': 0, 'absA': 0, 'absB': 0, 'absC': 0, 'sat': 0, 'round': '-', 'cond': '-',
           'tD': 'f32', 'dst': 'p' if dst is None else 'R'}; cat.update(attrs)
    cat['opcond'] = op if cat['cond'] == '-' else op + '.' + cat['cond']
    for x in 'ABC': cat['k' + x] = src.get(x, 'none').split(':')[0].split('.')[0]
    cat['anyR'] = int('R' in [cat['k' + x] for x in 'ABC'])                 # vertex: some operand is an attribute register
    return dict(name=name, words=tuple(w for w in g), bits=b, num=num, src=src, cat=cat, ctx=cx, set=setn, cls=c, form=formkey(src, cat))


def formkey(src, cat):
    """what kind of group this is: operation, kind and type of every operand and of the result, every modifier. A model
    prediction is only made for a combination that was captured, not for one put together from parts (fit.basis)"""
    kind = lambda x: src.get(x, '-').split(':')[0]
    mods = [k + '=' + str(v) for k, v in sorted(cat.items()) if k[:3] in ('neg', 'abs') and v or k in ('sat', 'round', 'byte') and v not in (0, '-')]
    return '%s %s,%s,%s>%s%s' % (cat['opcond'], kind('A'), kind('B'), kind('C'), (cat['tD'] if 'D' in src else 'p') if src.get('D') != 'I' else 'I', ''.join(' ' + m for m in mods))


def program(R, many_loads=False):
    """marks the op groups of one program with its shape: the forms of all of them (their order is the vendor's choice)"""
    f = tuple(sorted(r['form'] for r in R)); f = f if len(f) < 4 else ('%d independent groups' % len(f),) + tuple(sorted(set(f)))
    for r in R: r['prog'] = f + (('24 registers',) if many_loads else ())
    return R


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
            one = []
            for i, (o, (op, sl, at)) in enumerate(zip(ops, lab)):
                r = rec(s['name'] + ('#%d' % i if len(lab) > 1 else ''), o, op, sl, at, None if op == 'cmp' else rr[s['m']], octx(o, shell, st, i, reads, ll),
                        out.split('/')[0] + ('/blind' if 'blind' in out else ''))
                if r is None: skip['noform'] += 1; continue
                r['held'] = bool(s.get('holdout')) or 'blind' in out; one.append(r)
            R += program(one, len(shell) - len(st) > 2)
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
    return program(out, s['n'] > 16)


COMM = ('mul', 'add', 'min', 'max', 'fma')
TYPE = {(1, 0): 'f32', (0, 0): 'lo', (0, 1): 'hi', (1, 1): 'x2'}
D4 = (4, 16, 24, 33)


def is_move(g):
    """convert-form group without a modifier: what the vendor adds to bring a value to its store register"""
    return norm.cls(g) == 'float' and g[0] & 0x2083 == 3 and not (len(g) > 1 and g[1] & 0x02108000)


def relabel(s):
    """candidate label lists of a spec, best guess first. Two things are vendor choices, not encodings, and are read back from the
    group instead of claimed: the order of the two half-result groups, and which source of a commutative op sits in slot A.
    Adds labels for families that learn1 wrote without any (chains through a temporary, dot, divide, byte extracts)."""
    L0 = s.get('labels'); f, q, m = s['fam'], s['srcs'], s['m']; out = []
    if f == 'ceil': out.append([('mov', dict(C=q[0]), {'round': 'floor', 'negC': 1}, 'I'), ('mov', dict(C='I'), {'negC': 1}, m)])      # -floor(-x)
    elif L0:
        L0 = [tuple(x) for x in L0]; out.append(L0)
        if len(L0) == 2 and all(x[2].get('tD') in ('lo', 'hi') for x in L0):
            out.append(L0[::-1])
            if L0[0][1] == L0[1][1] and all(x[2].get('t' + y, x[2]['tD']) == x[2]['tD'] for x in L0 for y in x[1]):      # both halves in one group
                out.append([(L0[0][0], L0[0][1], {k: 'x2' if k[0] == 't' else v for k, v in L0[0][2].items()}, m)])
    elif f == 'chain_mm': out.append([('mul', dict(A=q[0], B=q[1]), {}, 'I'), ('mul', dict(A='I', B=q[2]), {}, m)])
    elif f == 'chain_am': out.append([('add', dict(A=q[0], C=q[1]), {}, 'I'), ('mul', dict(A='I', B=q[2]), {}, m)])
    elif f == 'chain_ma': out.append([('mul', dict(A=q[0], B=q[1]), {}, 'I'), ('min', dict(A='I', C=q[2]), {}, m)])
    elif f in ('dot2', 'dot3', 'dot4'):
        n = int(f[3]); o = [1, 0] + list(range(2, n)); g = [('mul', dict(A=q[1], B=q[n + 1]), {}, 'I')]
        for i in o[1:]: g.append(('fma', dict(A=q[i], B=q[n + i], C='I'), {}, 'I' if i != o[-1] else m))
        out.append(g)
    elif f in ('u8f', 'u16f'): out.append([(f + '.' + (s['attrs'].get('byte') or s['attrs'].get('half')), dict(A=q[0]), {}, m)])
    elif f == 'un8f': out.append([('un8f.' + s.get('attrs', {}).get('lane', 'y'), dict(A=q[0]), {}, m)])
    elif f in ('rcp', 'rsqrt'): out.append([(f, dict(A=q[0]), {}, m)])
    return out


def swaps(lab):
    """every choice of slot order for the commutative ops of a label list"""
    from itertools import product
    opt = []
    for op, sl, at, dd in lab:
        o = [(op, sl, at, dd)]; y = 'B' if 'B' in sl else 'C'
        # a constant sits in slot A next to an f32 register, but in slot B / C of the f16 groups learnt so far: read back too
        if op in COMM and y in sl and (not str(sl['A']).startswith(('K:', 'I')) or str(sl['A']).startswith('K:') and 'tD' in at):
            t = dict(at)
            for k in ('t', 'neg', 'abs'):
                a_, b_ = t.pop(k + 'A', None), t.pop(k + y, None)
                if a_ is not None: t[k + y] = a_
                if b_ is not None: t[k + 'A'] = b_
            o.append((op, dict(sl, **{'A': sl[y], y: sl['A']}), t, dd))
        opt.append(o)
    return [list(x) for x in product(*opt)]


def readback(ops, lab):
    """how many operand / result bits of the groups disagree with a label list (register numbers and f16 flags)"""
    from fit import CODE
    bad = 0
    for g, (op, sl, at, dd) in zip(ops, lab):
        b = norm.norm(g)
        if norm.cls(g) != 'float' or b is None: continue
        for x, v in sl.items():
            i, fl, h = CODE[x]; c = sum((b >> p & 1) << k for k, p in enumerate(i))
            if isinstance(v, int): bad += bin(c ^ v).count('1') + 4 * (TYPE[(b >> fl & 1, b >> h & 1)] != at.get('t' + x, 'f32'))
        if isinstance(dd, int): bad += bin(sum((b >> p & 1) << k for k, p in enumerate(D4)) ^ dd & 15).count('1') + 4 * (TYPE[(b >> 3 & 1, b >> 72 & 1)] != at.get('tD', 'f32'))
    return bad


def claims(s):
    """what a labelled spec claims before it runs: [(name, [record variants])]. Variants = the choices that are the vendor's and
    are not claimed (relabel): slot order of f16 operands, and one packed group instead of the two halves (name without #)"""
    L0 = [tuple(x) for x in s['labels']]; typed = any(k[0] == 't' and v != 'f32' for x in L0 for k, v in x[2].items()); out = []
    runs = [L0] + ([[swaps([x])[-1][0] for x in L0]] if typed else [])
    R = [hypo(dict(s, labels=x)) for x in runs]
    for i in range(len(L0)): out.append((R[0][i]['name'], [y[i] for y in R]))
    for lab in relabel(s)[1:]:
        if len(lab) == 1 and len(L0) == 2: out.append((s['name'], [hypo(dict(s, labels=x))[0] for x in ([lab], swaps(lab)[-1:]) for x in x]))
    return out


def learn(d):
    """captures of a learn batch directory -> (labelled records, positional programs, Counter of left-out programs).
    A label list is attached only if the number of op groups fits (plain moves the vendor added are set aside and counted);
    if no variant reads back exactly, the best one is used all the same: the contradiction must show in the report."""
    R, pos, skip = [], [], Counter()
    for s in json.load(open(os.path.join(d, 'spec.json'))):
        if s['kind'] in 'vp':
            p = os.path.join(d, 'out', s['name'] + '.va.ta3d')
            if not os.path.exists(p): skip['no dump'] += 1; continue
            if s['kind'] == 'p' and s['fam'] != 'probe':
                import valu
                pos.append(dict(name=s['name'], fam=s['name'], vars={}, held=False, groups=[tuple(g) for g in valu.vprog(p)])); continue
            if s['kind'] == 'v':
                x = vrec(s['name'], s, p, 'learn', skip)
                if x: x['pool'] = 'vertex float'; R.append(x)
            continue
        if s['kind'] in 'gf':
            p = os.path.join(d, 'out', s['name'] + '.va.ta3d')
            if not os.path.exists(p): skip['no dump'] += 1; continue
            import intr
            x = intr.load(p); pos.append(dict(name=s['name'], fam=s['fam'], vars=s['vars'], held=s['held'], groups=[tuple(g) for k in ('perdraw', 'perpixel') for g in x[k]], attrs=s['attrs']))
            continue
        p = os.path.join(d, 'out', s['name'] + '.bin')
        if not os.path.exists(p): skip['no dump'] += 1; continue
        c, _ = FL.program(p)
        if not c: skip['nodump'] += 1; continue
        if s['kind'] == 't':
            ops, _, st, g = FL.parts(c, 8); pos.append(dict(name=s['name'], fam=s['fam'], vars=s['vars'], held=s['held'], groups=[x for x in g if not L.is_mem(x) and not FL.is_end(x)], attrs=s['attrs'])); skip['positional only'] += 1; continue
        if s['fam'] in WHOLE:                                    # control flow / other loads: every group, by position
            g = L.groups(c); pos.append(dict(name=s['name'], fam=s['fam'], vars=s['vars'], held=s['held'], groups=g, attrs={})); skip['positional only'] += 1; continue
        ops, shell, st, g = FL.parts(c, s['n']); rr = FL.regs_of(st); wide = s['n'] > 16
        if len(rr) != s['n']: skip['store map'] += 1; continue
        if wide:                                                 # 24 registers: the op may sit between loads or stores
            mem = [i for i, x in enumerate(g) if L.is_mem(x)]; ops = [x for x in g[mem[0]:mem[-1]] if not L.is_mem(x) and not FL.is_end(x)]
            rr = list(range(s['n']))                             # the decoded store field has 3 bits only: here register = shell index, checked by the read-back
        v = {k: rr[x] if k in 'DABC' else x for k, x in s['vars'].items()}; best = None
        for lab in relabel(s):
            o = ops if len(ops) == len(lab) and not (wide and any(is_move(x) for x in ops)) else [x for x in ops if not is_move(x)]
            if not s.get('multi') and len(o) != len(lab): continue
            lab = [(op, {x: (rr[y] if isinstance(y, int) else y) for x, y in sl.items()}, at, rr[dd] if isinstance(dd, int) else dd) for op, sl, at, dd in lab]
            if s.get('multi'):                                   # one group per output: matched by the destination it writes
                byD = {x[3]: x for x in lab}
                lab = [byD.pop(sum((norm.norm(x) >> p & 1) << i for i, p in enumerate(D4)), None) for x in o]
                if None in lab: continue
            for k, w in enumerate(swaps(lab) if len(lab) < 5 else [[min(swaps([x]), key=lambda z: readback([y], z))[0] for y, x in zip(o, lab)]]):
                e = readback(o, w)
                if best is None or e < best[0]: best = (e, o, w, k)
        if best is None:
            pos.append(dict(name=s['name'], fam=s['fam'], vars=v, held=s['held'], groups=ops, attrs=s.get('attrs', {}))); skip['positional only' if not relabel(s) else 'other shape than labelled: ' + s['fam']] += 1; continue
        e, o, seq, _ = best
        if wide and e: skip['24 registers, renamed: ' + s['name']] += 1; continue
        if len(o) != len(ops): skip['moves set aside'] += 1
        shared = len({(y, x[2].get('t' + k)) for x in seq for k, y in x[1].items() if isinstance(y, int)}) < sum(isinstance(y, int) for x in seq for y in x[1].values())
        if e and not shared: skip['CONTRADICTION, read-back differs: ' + s['name']] += 1
        ll = last_load(shell, len(st), s['n'], s['m'], s['srcs'], rr) if s['m'] is not None else set()
        reads = [{y for y in x[1].values() if isinstance(y, int)} for x in seq]; one = []
        names = s.get('labels') or seq
        for i, (g_, x) in enumerate(zip(o, seq)):
            half = [k for k, z in enumerate(s.get('labels') or ()) if len(s['labels']) == len(seq) == 2 and z[2].get('tD') in ('lo', 'hi') and z[2]['tD'] == x[2].get('tD')]
            j = half[0] if half else i if s.get('multi') is None else next(k for k, z in enumerate(s['labels']) if rr[z[3]] == x[3])
            cx = octx(g_, shell, st, i, reads, ll)
            r = rec(s['name'] + ('#%d' % j if len(seq) > 1 else ''), g_, x[0], x[1], x[2], x[3] if isinstance(x[3], int) else None, cx, 'learn')
            if r is None: skip['no form'] += 1; continue
            if x[3] == 'I': r['src']['D'] = 'I'
            r['cat']['dst'] = 'I' if x[3] == 'I' else 'p' if x[3] is None else 'R'; r['form'] = formkey(r['src'], r['cat'])
            r['held'] = s['held']; r['pool'] = 'float, 24 registers' if wide else 'float, shared operands' if shared else None; one.append(r)
        R += program(one, wide)
    return R, pos, skip


# ------------------------------------------------------------------ vertex: isolated groups
def vrec(n, s, p, setn, skip):
    """record of one isolated vertex ALU group, or None with the reason counted"""
    import valu
    gs = valu.alu(p)
    if len(gs) != 1: skip['not one isolated group'] += 1; return None
    c = s['comps'][0]; sh = valu.shmap(p)
    used = sorted({'xyzw'.index(x[1]) for x in _comps(s['vert'])})
    fetch = {k: 4 + i for i, k in enumerate(used)} if 0 in used else {k: 4 + k for k in used}      # V1'
    ops = [(k, fetch.get(v - 4, v) if k == 'R' and v >= 4 else v) for k, v in valu.operands(c, sh)]
    op = c[0]
    if op in ('fma', 'nfma') and all(k != 'R' for k, _ in ops[:2]): skip['uniform product moved out'] += 1; return None
    lab = vlabel(op, ops, gs[0])
    if lab is None: skip['CONTRADICTION, no slot order reads back: ' + n] += 1; return None
    r = rec(n, gs[0], {'sub': 'add', 'nfma': 'fma'}.get(op, op), lab[0], lab[1], None, {}, setn)
    r['held'] = bool(s.get('held')); return program([r])[0]


def vertex(sets=('cap8', 'cap13', 'cap8/blind', 'cap13/blind')):
    import valu
    R, skip = [], Counter()
    for d in sets:
        sp = os.path.join(PVRSP, d, 'spec.json')
        if not os.path.exists(sp): continue
        for n, s in sorted(json.load(open(sp)).items()):
            p = os.path.join(PVRSP, d, 'out', n + '.va.ta3d')
            if not isinstance(s, dict) or not s.get('comps') or not os.path.exists(p): continue
            if s['fam'] != 'I': skip['not one isolated group'] += 1; continue
            x = vrec(n, s, p, d, skip)
            if x: x['held'] = 'blind' in d; R.append(x)
    return R, skip


def _comps(src):
    import re
    return re.findall(r'\b(q\.[xyzw])', src.split('void main')[1]) and [(0, m) for m in re.findall(r'\bq\.([xyzw])', src.split('void main')[1])]


AF, BF, CF = (6, 12, 20, 19, 29, 28), (22, 32, 38, 40, 50), (14, 21, 25, 27, 37)


def vlabel(op, ops, g):
    """operand order in the slots: the one whose register numbers the compute-decoded fields read back (None if not unique)"""
    b = norm.norm(g, 'float'); get = lambda f: sum((b >> p & 1) << i for i, p in enumerate(f))
    val = {'A': get(AF), 'B': get(BF), 'C': get(CF)}
    n = {'add': 'AC', 'sub': 'AC', 'mul': 'AB', 'fma': 'ABC', 'nfma': 'ABC', 'min': 'AC', 'max': 'AC'}[op]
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
