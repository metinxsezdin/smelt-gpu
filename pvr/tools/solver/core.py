"""Field solver: (input variables -> vendor word bits) records in, field table out. Pure search, no guessing.

Record = (vars {name: int}, bits int, nbits). Steps per record group:
 1. constant bits; noise bits (differ between records whose vars are all equal = operands/allocations) are excluded.
 2. one-var diff: for every pair differing in exactly ONE var X, the flipped bits go to cand[X]. A bit can only be
    attributed to X if it is in cand[X] (stops false hits from correlated vars).
 3. per bit: which (X, transform, value bit s) it equals on ALL records -> bit-slice fields (non-contiguous allowed).
    transforms: X, X+c (c in -2..2), log2 X (powers of two only).
 4. remaining cand bits that are a function of X (equal X => equal bits, on all records) in one 32-bit word run:
    affine fit field = a*X + c (a = +-2^k), else table.
 5. decoded only if >= 3 distinct FIELD values, fit holds on every record, no bit claimed by two vars.
    Everything else: 'partial' (fits but < 3 values / gaps / shared bits) or unknown."""
from itertools import combinations

def T(name, x):
    if name == 'id': return x
    if name.startswith('add'): return x + int(name[3:])
    if name.startswith('shr'): return x >> int(name[3:])
    if name == 'log2': return x.bit_length() - 1 if x > 0 and x & (x - 1) == 0 else None
TRANS = ['id', 'add-1', 'add1', 'add-2', 'add2', 'shr1', 'log2']

def solve(recs, nbits, names=None):
    # fit-only evidence (no one-var pair) is admitted when chance agreement is small: ~560 hypotheses per bit,
    # p ~ 560 * 2^-n < 1% needs n >= 16 records; the field is marked evidence='fit' then.
    fitok = len(recs) >= 16
    names = names or sorted({k for v, _ in recs for k in v})
    names = [n for n in names if all(n in v for v, _ in recs) and len({v[n] for v, _ in recs}) > 1]
    col = lambda p: [b >> p & 1 for _, b in recs]
    const = [p for p in range(nbits) if len(set(col(p))) == 1]
    noise = 0; cand = {n: 0 for n in names}; npairs = {n: 0 for n in names}
    for (va, ba), (vb, bb) in combinations(recs, 2):
        d = [n for n in names if va.get(n) != vb.get(n)]
        if not d: noise |= ba ^ bb
        elif len(d) == 1: cand[d[0]] |= ba ^ bb; npairs[d[0]] += 1
    for n in names: cand[n] &= ~noise
    live = [p for p in range(nbits) if p not in const and not noise >> p & 1]
    # 3. bit slices
    slices = {}   # (X, t) -> {s: [p]}
    claims = {}   # p -> set of X
    for p in live:
        c = col(p)
        for n in names:
            if not cand[n] >> p & 1 and not fitok: continue
            for t in TRANS:
                vals = [T(t, v.get(n, 0)) for v, _ in recs]
                if any(x is None or x < 0 for x in vals): continue
                for s in range(16):
                    if all((x >> s & 1) == y for x, y in zip(vals, c)):
                        slices.setdefault((n, t), {}).setdefault(s, []).append(p); claims.setdefault(p, set()).add(n)
    fields = []
    for (n, t), S in slices.items():
        vals = [T(t, v[n]) for v, _ in recs]
        top = max(vals).bit_length()
        bits = [S.get(s) for s in range(max(top, max(S) + 1))]
        gaps = [s for s in range(top) if not S.get(s)]
        shared = sorted(p for b in bits if b for p in b if len(claims[p]) > 1)
        nv = len(set(vals))
        ok = nv >= 3 and not gaps and not shared
        ev = 'pair' if all(cand[n] >> p & 1 for b in bits if b for p in b) else 'fit'
        fields.append(dict(var=n, kind='slice', trans=t, evidence=ev, bits=bits, values=nv, gaps=gaps, shared=shared,
                           status='decoded' if ok else 'partial'))
    # keep one transform per var: decoded first, then fewest gaps, then 'id'
    best = {}
    for f in fields:
        k = (f['status'] != 'decoded', len(f['gaps']), f['trans'] != 'id')
        if f['var'] not in best or k < best[f['var']][0]: best[f['var']] = (k, f)
    fields = [f for _, f in best.values()]
    # drop slices dominated: same var, a transform whose bits are a subset of a decoded one
    sliced = {p for p in claims}
    # 4. affine / table on function-of-X runs inside 32-bit words
    for n in names:
        xs = [v.get(n) for v, _ in recs]
        fd = [p for p in live if (cand[n] >> p & 1 or fitok) and p not in sliced and
              all(len({b >> p & 1 for (v, b) in recs if v.get(n) == x}) == 1 for x in set(xs))]
        isfd = lambda m, p: (cand[m] >> p & 1 or fitok) and all(len({b >> p & 1 for (v, b) in recs if v.get(m) == y}) == 1
                                                      for y in {v.get(m) for v, _ in recs})
        fd = [p for p in fd if not any(m != n and isfd(m, p) for m in names)]
        runs = []
        for p in fd:
            if runs and p == runs[-1][-1] + 1 and p // 32 == runs[-1][0] // 32: runs[-1].append(p)
            else: runs.append([p])
        for ps in runs:
            lo, hi = min(ps), max(ps); width = hi - lo + 1
            F = [b >> lo & ((1 << width) - 1) for _, b in recs]
            nv = len(set(F)); fit = None
            for k in range(0, 13):
                for sg in (1, -1):
                    a = sg << k
                    c = F[0] - a * xs[0]
                    if all(f == a * x + c for f, x in zip(F, xs)): fit = (a, c); break
                if fit: break
            tbl = {}
            for x, f in zip(xs, F): tbl.setdefault(x, set()).add(f)
            shared = []
            fields.append(dict(var=n, kind='affine' if fit else 'table', evidence='pair' if all(cand[n] >> p & 1 for p in ps) else 'fit', bits=list(range(lo, hi + 1)),
                               fit=fit, table=None if fit else {x: sorted(f)[0] for x, f in sorted(tbl.items())},
                               values=nv, gaps=[], shared=shared,
                               # a table needs repeats: with every value seen once, any bit is 'a function of X'
                               status='decoded' if nv >= 3 and not shared and (fit or len(xs) - len(set(xs)) >= 3) else 'partial'))
    claimed = {p for f in fields for b in (f['bits'] if f['kind'] != 'slice' else [q for x in f['bits'] if x for q in x]) for p in [b]}
    unknown = [p for p in live if p not in claimed]
    return dict(n=len(recs), vars=names, const=const, noise=[p for p in range(nbits) if noise >> p & 1],
                pairs=npairs, fields=fields, unknown=unknown)

def fmt(f):
    if f['kind'] == 'slice':
        return f"{f['var']}[{f['trans']}] value bit->pos {['-' if b is None else '/'.join(map(str, b)) for b in f['bits']]}"
    if f['kind'] == 'affine':
        return f"{f['var']} bits {f['bits'][0]}-{f['bits'][-1]} = {f['fit'][0]}*x + c"
    return f"{f['var']} bits {f['bits'][0]}-{f['bits'][-1]} table over {f['values']} values"
