"""Strict field solver on normalised groups (norm.py). Pure search over the captures; it never guesses.

A record is dict(name, bits, num={slot: register}, src={slot: 'none'|'R'|'S'|'K:value'}, cat={attr: value}, ctx={...}).
For every group bit ALL rules of this small vocabulary that hold on EVERY record are collected:
  const       the bit never changes
  slice X s   the bit is bit s of register operand X (when X is not a register: a table per operand kind / constant)
  cat a       the bit is a function of one attribute (op, operand kind, negate, condition, ...)
  ctx c       the bit follows one bit of the neighbouring memory groups (scheduling, not an operand)
Status, the repository rule by construction:
  decoded     register field: >= 3 distinct values, every value bit up to the highest seen has exactly one kind of
              explanation, no other rule explains the same bits, and no capture disagrees (a rule that fails on one
              capture is not collected at all).
              register fields also need enough captures: an accidental fit of some rule to some bit must be below 1 %.
              table (attribute with >= 3 values): >= 3 values with at least 2 captures each; values seen in one capture are
              listed as open, and so are bits that only such values set.
              1-bit setting: both values captured, and in every pair of captures that differs only in the setting exactly
              that one bit flips (at least one such pair).
  partial     a rule holds but a condition above is missing (named)
  unknown     no rule of the vocabulary holds: reported as u<bit>
"""
import os, sys
from collections import Counter, defaultdict
from itertools import combinations
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'solver'))
import norm
from core import T as TRANSFORM  # noqa: E402  the value transforms of the first solver ('id' is the only one needed so far)

# Operand code of the float groups: 7-bit index, f32 flag, high-half flag, per slot. Weights 1-8 (A, B) and 1-4 (C) come
# out of the register sweeps; the higher weights and the two flags are the hypothesis "one operand code, the same in
# every slot", which constants() tests: the same constant must read the same code wherever it is captured.
CODE = {'A': ((6, 12, 20, 19, 29, 28, 46), 9, 81), 'B': ((22, 32, 38, 40, 50, 58, 71), 10, 80), 'C': ((14, 21, 25, 27, 37, 39, 51), 26, 79)}


MIN_SEEN = 3         # captures of a program shape / constant before it counts as covered (the repository's rule of three)


def code(bits, x):
    """(index, f32 flag, high half) that slot x of a normalised float group holds"""
    i, f, h = CODE[x]
    return sum((bits >> p & 1) << s for s, p in enumerate(i)), bits >> f & 1, bits >> h & 1


def constants(R):
    """value -> {code: [(slot, name)]} over every record with a constant operand; one code per value = consistent"""
    T = defaultdict(lambda: defaultdict(list))
    for r in R:
        for x, v in r['src'].items():
            if v[:2] == 'K:' and v[-3:] not in ('.lo', '.hi') and x in CODE: T[v[2:]][code(r['bits'], x)].append((x, r['name']))
    return T
BITS = [p for p in range(norm.NBITS) if p not in norm.ENDBITS]


def dedupe(R):
    """identical (operands, attributes, context, words) count once: repeats would leak into the held-out score"""
    seen, out = set(), []
    for r in R:
        k = (r['bits'], tuple(sorted(r['num'].items())), tuple(sorted(r['src'].items())), tuple(sorted(r['cat'].items())))
        if k not in seen: seen.add(k); out.append(r)
    return out


class Model:
    def __init__(self, R, attrs=None, floats=True):
        self.R = R; self.floats = floats; n = len(R); self.all = (1 << n) - 1
        self.slots = sorted({x for r in R for x in list(r['num']) + list(r['src'])}, key=lambda x: (x != 'D', x))
        self.col = {p: sum((r['bits'] >> p & 1) << i for i, r in enumerate(R)) for p in BITS}
        self.attrs = attrs or sorted({a for r in R for a in r['cat']})
        # value masks per attribute (operand kinds are attributes too)
        self.val = {}
        for a in self.attrs: self.val[('cat', a)] = self.masks(lambda r: r['cat'].get(a, '-'))
        for x in self.slots: self.val[('cat', 'src' + x)] = self.masks(lambda r: r['src'].get(x, 'none'))
        self.val = {k: v for k, v in self.val.items() if len(v) > 1}
        self.reg = {x: sum((x in r['num']) << i for i, r in enumerate(R)) for x in self.slots}
        self.sl = {}
        for x in self.slots:
            top = max([r['num'][x].bit_length() for r in R if x in r['num']] or [0])
            for s in range(top):
                m = sum((TRANSFORM('id', r['num'][x]) >> s & 1) << i for i, r in enumerate(R) if x in r['num'])
                if m and m != self.reg[x]: self.sl[(x, s)] = m
        self.ctx = defaultdict(list)                                # column -> names (equal columns are one hypothesis)
        for c in sorted({c for r in R for c in r['ctx']}):
            if not all(c in r['ctx'] for r in R): continue
            m = sum(r['ctx'][c] << i for i, r in enumerate(R))
            if m and m != self.all: self.ctx[m].append(c)
        self.rules = {p: self.search(p) for p in BITS}
        live = sum(self.rules[p][:1] != [('const', 0)] and self.rules[p][:1] != [('const', 1)] for p in BITS)
        # chance that some rule of the vocabulary fits some live bit by accident; a register rule only counts the captures with that operand
        self.chance = lambda k: live * (len(self.sl) + len(self.val) + len(self.ctx)) * 0.5 ** k
        self.small = self.chance(n) > 0.01
        self.formbits = {(r.get('form'), x, s) for r in R for x, v in r['num'].items() for s in range(3, v.bit_length()) if v >> s & 1}
        self.ctxseen = {(c, r['ctx'][c]) for r in R for c in r['ctx']}
        # two different operations whose groups differ in nothing but register fields, scheduling and unexplained bits: what
        # tells them apart is not in the group, so neither may be predicted or called decoded
        hide = sum(1 << p for p in BITS if not self.rules[p] or any(u[0] in ('slice', 'ctx') for u in self.rules[p])); T = defaultdict(set)
        for r in R:
            if r.get('form'): T[(r['bits'] & ~hide, tuple(sorted(k for k in r['src'].values() if k[:2] == 'K:')))].add(r['form'])
        self.clash = sorted(sorted(x) for x in T.values() if len(x) > 1)
        self.byform = defaultdict(list)
        for r in R: self.byform[r.get('form')].append(r)
        self.shapes = Counter(p for p, _ in {(r.get('prog'), r['name'].split('#')[0]) for r in R})
        self.kseen = Counter((x, k) for r in R for x, k in r['src'].items() if k[:2] == 'K:')
        self.kcode = {k: next(iter(c)) for k, c in constants(R).items() if len(c) == 1} if floats else {}

    def masks(self, f):
        d = defaultdict(int)
        for i, r in enumerate(self.R): d[f(r)] |= 1 << i
        return dict(d)

    def search(self, p):
        c = self.col[p]
        if c == 0 or c == self.all: return [('const', int(c != 0))]
        out = []
        for (x, s), m in self.sl.items():
            if (c ^ m) & self.reg[x]: continue
            rest = [(v, k) for v, k in self.val.get(('cat', 'src' + x), {}).items() if not k & self.reg[x]]
            if all(c & k in (0, k) for _, k in rest): out.append(('slice', x, s))
        for key, vm in self.val.items():
            if all(c & k in (0, k) for k in vm.values()): out.append(key)
        # a coarser attribute that holds makes every refinement of it hold too: keep the coarsest only
        cats = [u for u in out if u[0] == 'cat']
        out = [u for u in out if u[0] != 'cat' or not any(w != u and self.coarser(w, u) for w in cats)]
        for m, names in self.ctx.items():
            if c == m: out.append(('ctx', names[0], 0))
            elif c == self.all ^ m: out.append(('ctx', names[0], 1))
        return out

    def coarser(self, a, b):
        """partition a is strictly coarser than b (or equal and earlier in name order)"""
        A, B = self.val[a].values(), self.val[b].values()
        if not all(any(k & ~m == 0 for m in A) for k in B): return False
        return len(A) < len(B) or a < b

    # ---------------------------------------------------------------- prediction
    def value(self, p, rule, r):
        """bit p of record r under a rule learnt here; None = the training captures do not say"""
        if rule[0] == 'const': return rule[1]
        if rule[0] == 'ctx':
            v = r['ctx'].get(rule[1]); return None if v is None else v ^ rule[2]
        if rule[0] == 'slice' and rule[1] in r['num']:
            v = r['num'][rule[1]]
            return v >> rule[2] & 1
        a = 'src' + rule[1] if rule[0] == 'slice' else rule[1]
        v = r['src'].get(a[3:], 'none') if a[:3] == 'src' else r['cat'].get(a, '-')
        k = self.val.get(('cat', a), {}).get(v)
        if k is None: return None
        return int(self.col[p] & k != 0)

    def fromcode(self, p, x, v):
        """bit p of slot x for a constant never seen in this slot but seen in another one (CODE)"""
        c = self.kcode.get(v[2:]) if v[:2] == 'K:' else None
        if c is None or x not in CODE: return None
        i, f, h = CODE[x]
        if p in i: return c[0] >> i.index(p) & 1
        return c[1] if p == f else c[2] if p == h else None

    def seen(self, r):
        """a new value of an attribute, or a register bit never seen set, cannot be predicted by a 'const' bit"""
        miss = []
        for (k, a), vm in self.val.items():
            v = r['src'].get(a[3:], 'none') if a[:3] == 'src' else r['cat'].get(a, '-')
            if v not in vm and not (a[:3] == 'src' and v[2:] in self.kcode): miss.append('%s=%s' % (a, v))
        for a in self.attrs:
            if ('cat', a) not in self.val and self.R and r['cat'].get(a, '-') != self.R[0]['cat'].get(a, '-'): miss.append(a)
        for x in self.slots:
            for s in range(r['num'].get(x, 0).bit_length()):
                if r['num'][x] >> s & 1 and (x, s) not in self.sl: miss.append('%s bit %d' % (x, s))
        return miss

    def basis(self, r):
        """[] if r lies inside what the captures cover, else the reasons why a prediction would be put together from parts:
        a rule holds only in the domain it was seen in. Covered = at least MIN_SEEN captures of the same program shape
        (the forms of all its op groups: operations, operand kinds and types, modifiers) and of every constant in its slot,
        and every register weight of 8 or more seen set in that slot of that form"""
        out = []
        if self.shapes[r.get('prog')] < MIN_SEEN: out.append('shape %s' % (r.get('prog'),))
        for x, k in r['src'].items():
            if k[:2] == 'K:' and self.kseen[(x, k)] < MIN_SEEN: out.append('%s=%s' % (x, k))
        for x, v in r['num'].items():
            out += ['%s bit %d not seen in this form' % (x, s) for s in range(3, v.bit_length()) if v >> s & 1 and (r.get('form'), x, s) not in self.formbits]
        if self.small: out.append('pool of %d captures only' % len(self.R))
        if any(r.get('form') in x for x in self.clash): out.append('same group as another operation')
        new = sorted(c for c, v in r['ctx'].items() if (c, v) not in self.ctxseen)
        if new: out.append('neighbourhood never seen: %s' % new[:2])
        return out

    def predict_h(self, r):
        """-> (bits, undecided, unseen, basis). basis == []: a model prediction. Otherwise a hypothesis: the additive rules
        carried outside their domain, plus two guesses for values never seen: the CODE bit of a register weight, and the
        operand types (f32 flag, high flag) = f32 (1,0), f16 low (0,0), f16 high (0,1), both halves packed (1,1), in the
        result bits 3 and 72 with the same table. A hypothesis is never counted as decoded."""
        v, und, un = self.predict(r); base = self.basis(r); TY = {'lo': (0, 0), 'hi': (0, 1), 'x2': (1, 1)}
        def weights(v, un):
            left = []
            for u in un:
                x = u.split(' bit ')
                if len(x) == 2 and x[0] in CODE and int(x[1]) < 7: v |= 1 << CODE[x[0]][0][int(x[1])]; base.append(u)
                else: left.append(u)
            return v, left
        if self.floats: v, un = weights(v, un)
        if not self.floats or not [u for u in un if u[:2] == 'tD' or u[:3] == 'src' and u[-2:] in TY]: return v, und, un, base
        q = dict(r, cat=dict(r['cat'], tD='f32'), src={x: k[:-3] if k[-2:] in TY and k[-3] == '.' else k for x, k in r['src'].items()}); v, und, un = self.predict(q); v, un = weights(v, un)
        def flag(p, b): nonlocal v, und; v = v & ~(1 << p) | b << p; und = [z for z in und if z != p]
        for x, k in r['src'].items():
            if k[-2:] in TY and k[-3] == '.': flag(CODE[x][1], TY[k[-2:]][0]); flag(CODE[x][2], TY[k[-2:]][1])
        if r['cat']['tD'] != 'f32': flag(3, TY[r['cat']['tD']][0]); flag(72, TY[r['cat']['tD']][1])
        return v, und, un, base or ['operand type']

    def predict(self, r):
        """(96-bit prediction, undecided bits, reasons). A bit is undecided when no rule is left or the rules disagree."""
        v, und = 0, []; over = {}
        for x, k in r['src'].items():                               # constant new in this slot, code known from another
            if k[:2] == 'K:' and x in CODE and k not in self.val.get(('cat', 'src' + x), {}) and k[2:] in self.kcode:
                over.update({p: self.fromcode(p, x, k) for p in CODE[x][0] + CODE[x][1:]})
        for p in BITS:
            if p in over: v |= over[p] << p; continue
            vs = {x for x in (self.value(p, u, r) for u in self.rules[p]) if x is not None}
            if not self.rules[p]:                                       # no rule for the whole pool: only what never changed inside this form
                c = {z['bits'] >> p & 1 for z in self.byform[r.get('form')]}
                if len(self.byform[r.get('form')]) >= 3 and len(c) == 1: vs = c
            if len(vs) == 1: v |= vs.pop() << p
            else: und.append(p)
        return v, und, self.seen(r)

    # ---------------------------------------------------------------- status table
    def onebit(self, a, val):
        """pairs that differ only in the binary attribute a -> list of flipped bit sets (context-only bits removed)"""
        ctxbits = {p for p in BITS if self.rules[p] and all(u[0] == 'ctx' for u in self.rules[p])}
        key = lambda r: (tuple(sorted(r['num'].items())), tuple(sorted((k, v) for k, v in r['src'].items())),
                         tuple(sorted((k, v) for k, v in r['cat'].items() if k != a)))
        g = defaultdict(list)
        for r in self.R: g[key(r)].append(r)
        out = []
        for L in g.values():
            for x, y in combinations(L, 2):
                if x['cat'].get(a) != y['cat'].get(a):
                    d = x['bits'] ^ y['bits']
                    out.append((tuple(p for p in BITS if d >> p & 1 and p not in ctxbits), x['name'], y['name']))
        return out

    def table(self):
        F = []
        for x in self.slots:
            vals = {r['num'][x] for r in self.R if x in r['num']}
            if not vals: continue
            sl = defaultdict(list); clash = []
            for p in BITS:
                here = [u for u in self.rules[p] if u[0] == 'slice' and u[1] == x]
                for u in here: sl[u[2]].append(p)
                if here and len(self.rules[p]) > 1: clash.append((p, [u for u in self.rules[p] if u not in here[:1]]))
            top = max(vals).bit_length(); gaps = [s for s in range(top) if s not in sl]
            why = []
            if len(vals) < 3: why.append('only %d values' % len(vals))
            if gaps: why.append('no bit for value bit %s' % gaps)
            if self.chance(sum(x in r['num'] for r in self.R)) > 0.01: why.append('%d captures: a chance fit is possible' % sum(x in r['num'] for r in self.R))
            if clash: why.append('confounded %s' % [(p, [' '.join(map(str, u)) for u in us]) for p, us in clash])
            F.append(dict(field='reg ' + x, bits=[sl.get(s, []) for s in range(top)], values=sorted(vals),
                          support=sum(x in r['num'] for r in self.R), status='partial' if why else 'decoded', why=why))
        for (k, a), vm in self.val.items():
            mine = [p for p in BITS if (k, a) in self.rules[p]]
            only = [p for p in mine if len([u for u in self.rules[p] if u[0] != 'slice' or u[1] != a[3:]]) == 1
                    and not any(u[0] == 'slice' for u in self.rules[p])]
            if not mine: continue
            why = []; note = []; names = sorted(map(str, vm)); sup = {v: bin(m).count('1') for v, m in vm.items()}
            if len(only) < len(mine):
                why.append('bits %s also fit %s' % ([p for p in mine if p not in only], sorted({' '.join(map(str, u)) for p in mine if p not in only for u in self.rules[p] if u != (k, a)})[:6]))
            pairs = []
            if len(vm) == 2 and a in self.attrs:
                pairs = self.onebit(a, vm); fl = {x[0] for x in pairs}
                if not pairs: why.append('no pair of captures that differs only here')
                elif len(fl) != 1 or len(next(iter(fl))) != 1: why.append('pairs flip %s' % sorted(fl)[:4])
                elif list(fl)[0][0] not in only: why.append('the flipped bit has another explanation')
                bits = [list(next(iter(fl)))[0]] if not why else only
                if not why: only = bits
            else:
                good = {v: m for v, m in vm.items() if sup[v] >= 2}; once = sorted(str(v) for v in vm if v not in good)
                solid = [p for p in only if len({self.col[p] & m != 0 for m in good.values()}) == 2]
                note = (['open, seen in one capture: %s' % ', '.join(once)] if once else []) + (['bits %s rest on those only' % [p for p in only if p not in solid]] if solid != only else [])
                if self.small: why.append('%d captures: a chance fit is possible' % len(self.R))
                if len(vm) < 3: why.append('two values, not a 1-bit setting')
                elif len(good) < 3 or not solid: why.append('fewer than 3 values with 2 captures')
                if not why: only = solid
            F.append(dict(field=a, bits=only, values=names, support=sup, pairs=len(pairs), status='partial' if why else 'decoded', why=why + note,
                          table={str(v): ''.join(str(int(self.col[p] & m != 0)) for p in only) for v, m in vm.items()}))
        ctx = {p: [self.ctxnames(u) for u in self.rules[p]] for p in BITS if self.rules[p] and all(u[0] == 'ctx' for u in self.rules[p])}
        unk = [p for p in BITS if not self.rules[p]]
        const = [p for p in BITS if self.rules[p] and self.rules[p][0][0] == 'const']
        return dict(n=len(self.R), fields=F, context=ctx, unknown=unk, const=len(const))

    def ctxnames(self, u):
        for m, names in self.ctx.items():
            if u[1] in names: return ('~' if u[2] else '') + '/'.join(names[:4])

    def blame(self, p):
        """for an unknown bit: the best rule and the captures that contradict it (named, never dropped)"""
        c = self.col[p]; best = None
        cand = [(('slice', x, s), (c ^ m) & self.reg[x]) for (x, s), m in self.sl.items() if self.reg[x] == self.all]
        cand += [(('ctx', n[0], 0), c ^ m) for m, n in self.ctx.items()] + [(('ctx', n[0], 1), c ^ m ^ self.all) for m, n in self.ctx.items()]
        for key, vm in self.val.items():
            bad = 0
            for k in vm.values(): bad |= min((c & k, k & ~c), key=lambda z: bin(z).count('1'))
            cand.append((key, bad))
        for u, bad in cand:
            k = bin(bad).count('1')
            if best is None or k < best[1]: best = (u, k, bad)
        return best and (best[0], best[1], [r['name'] for i, r in enumerate(self.R) if best[2] >> i & 1][:6])


def holdout(R, key=None, folds=5, seed=1, cls='float'):
    """Hide part of the captures, fit on the rest, predict the whole hidden group (length included).
    key=None: seeded random folds; key=f: every value of f(record) is hidden as a whole. -> Counter, list of misses"""
    import random
    R = dedupe(R); idx = list(range(len(R)))
    if key is None:
        random.Random(seed).shuffle(idx); parts = [idx[i::folds] for i in range(folds)]
    else:
        g = defaultdict(list)
        for i in idx: g[key(R[i])].append(i)
        parts = [v for v in g.values()]
    sc, miss = Counter(), []
    for part in parts:
        hid = set(part); M = Model([R[i] for i in idx if i not in hid], floats=cls == 'float')
        for i in part: score(M, R[i], sc, miss, cls)
    return sc, miss


def score(M, r, sc, miss, cls='float'):
    """model predictions (inside the captured domain) and hypotheses are counted apart"""
    v, und, unseen, base = M.predict_h(r); want = r['bits']; k = 'hypothesis ' if base else 'model '
    if und or unseen: sc['refused'] += 1
    elif norm.denorm(v, cls) == r['words']: sc[k + 'right'] += 1
    else: sc[k + 'wrong'] += 1; miss.append((r['name'], k + 'wrong', [p for p in BITS if (v ^ want) >> p & 1], base))
