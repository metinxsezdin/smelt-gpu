"""Analysis for the float / compare / branch batch (pvr/FLT-NOTES.md). Reads only; never edits predictions.json.
  python3 flt_ana.py --check RES EXP                 numeric check of one run (exit 0 ok, 3 mismatch, 4 unreadable)
  python3 flt_ana.py --int-selftest ALUDUMPS ALUSPEC  fit integer fields on batch 4 training rows, score held-outs
  python3 flt_ana.py --float-rules ALUDUMPS ALUSPEC   frozen float rules (flt_lib) on batch 4 float held-outs
  python3 flt_ana.py --loads ALUDUMPS ALUSPEC         load C/tag/count against the store registers (batch 4)
  python3 flt_ana.py --decode5 DUMPS SPECDIR          batch 5 rules (fixed on training rows) on the held-outs
  python3 flt_ana.py DUMPS SPECDIR [ALUDUMPS]         the new batch: numeric checks, pre-registered predictions,
                                                      field fits + held-out byte-for-byte, branch/loop diffs, constants
Op group = alu_ana2 rule F1 (last non-memory group between the last load and the first store); an end group 1c..0080
is never an op group (asserted in flt_lib.parts)."""
import glob, hashlib, json, os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import flt_lib as FL, alu_lib as L  # noqa: E402

COMM = {"iadd", "iadd16", "imul", "fadd", "fmul", "fmul16", "fnadd", "faadd", "fnmul", "fadd16", "fmin", "fmax", "hadd", "hmul"}
def quant(s, st):
    R = FL.regs_of(st); N = s.get("n", 8)
    if len(R) < N or s.get("m") is None: return None
    R = R[-N:]; q = {"dst": R[s["m"]]}; src = [R[k] for k in s["srcs"]]
    if s["fam"] in COMM and len(src) >= 2: src[:2] = sorted(src[:2])
    if s["fam"] in ("fma", "fmac", "imad", "fma16", "hfma") and len(src) == 3: src[:2] = sorted(src[:2])
    for n, v in zip("abcd", src): q[n] = v
    return q

def rows_of(dumps, spec):
    S = json.load(open(spec)); rows = []
    for s in S:
        f = os.path.join(dumps, s["name"] + ".bin")
        if s["fam"] in ("base", "mov", "dup") or not os.path.exists(f): continue
        c, _ = FL.program(f)
        if not c: continue
        ops, shell, st, g = FL.parts(c, s.get("n", 8))
        q = quant(s, st) if ops else None
        if q: rows.append(dict(s=s, op=ops[-1], shell=shell, q=q, nops=len(ops)))
    return S, rows

def score(rows, fields_for, label, flags=False):
    """held-out byte-for-byte per family: template = training group of the same family, length and shell (else
    same length); fields from fields_for(fam, training rows of that length) -> dict or None"""
    tot = {}
    for r in [r for r in rows if r["s"]["holdout"]]:
        fam = r["s"]["fam"]; ln = len(r["op"])
        own = [t for t in rows if t["s"]["fam"] == fam and not t["s"]["holdout"] and len(t["op"]) == ln]
        ok, why = False, ""
        if not own: why = f"no training group of length {ln}"
        else:
            F = fields_for(fam, own)
            if F is None: why = "no fields"
            else:
                tm = next((t for t in own if t["shell"] == r["shell"]), own[0])
                v = FL.predict(F, L.gint(tm["op"]), r["q"])
                if v is not None and flags and fam in ("iadd", "iadd16", "isub", "imul", "imad"):
                    v = L.put(v, (18,), int(r["shell"][-1].startswith("4e84")))
                    if ln == 3: v = L.put(v, (87,), int(r["shell"][0].startswith("4ec1")))
                w = L.gint(r["op"])
                if v is None: why = "value bit without field bit"
                elif v == w: ok = True
                else: why = f"bits {[b for b in range(ln * 32) if (v ^ w) >> b & 1]}"
        t = tot.setdefault(fam, [0, 0]); t[0] += ok; t[1] += 1
        print(f"  {label} {fam:7} {r['s']['name']:18} {'RIGHT' if ok else 'WRONG ' + why}")
    a = sum(x[0] for x in tot.values()); b = sum(x[1] for x in tot.values())
    print(f"  {label}: " + ", ".join(f"{k} {v[0]}/{v[1]}" for k, v in tot.items()) + f"; TOTAL {a}/{b}")
    return a, b

# ------------------------------------------------------------------ integer self-test (must recover the known fields)
KNOWN = {"dst": [19, 41, 53, 59], "a_add": [15, 38, 37, 40], "b": [6, 16, 17, 36], "a_mul": [42, 61, 57, 74]}
def int_selftest(dumps, spec):
    S, rows = rows_of(dumps, spec); ok = True
    for fams, akey in ((("iadd", "iadd16", "isub"), "a_add"), (("imul", "imad"), "a_mul")):
        tr = [r for r in rows if r["s"]["fam"] in fams and not r["s"]["holdout"]]
        ln = max({len(r["op"]) for r in tr}, key=lambda n: sum(len(r["op"]) == n for r in tr))
        tr = [r for r in tr if len(r["op"]) == ln]      # one group form (the most common length): flags differ per form
        F, un = FL.fit([(L.gint(r["op"]), r["q"]) for r in tr], ["dst", "a", "b"])
        print(f"fit {fams} on {len(tr)} training groups of {ln} words: " + "; ".join(f"{n} {F.get(n)}" for n in ("dst", "a", "b")))
        for n, key in (("dst", "dst"), ("a", akey), ("b", "b")):
            got = F.get(n) or []; want = KNOWN[key]
            hit = [w for s_, w in enumerate(want) if s_ < len(got) and got[s_] and w in got[s_]]
            print(f"   {n}: known {want}, recovered {len(hit)} of {len(want)} weights")
            ok &= len(hit) >= 3
    fits = lambda fam, own: FL.fit([(L.gint(t["op"]), t["q"]) for t in own], ["dst", "a", "b", "c"])[0]
    ints = [r for r in rows if r["s"]["fam"] in ("iadd", "iadd16", "isub", "imul", "imad")]
    a, b = score(ints, fits, "fit")
    a2, b2 = score(ints, fits, "fit+flags", flags=True)
    rules = lambda fam, own: (FL.INT_RULES["mul"] | ({"c": [[15], [38], [37]]} if fam == "imad" else {})) if fam in ("imul", "imad") else FL.INT_RULES["add"]
    a3, b3 = score(ints, rules, "rules+flags", flags=True)
    print(f"INT SELFTEST: fields {'RECOVERED' if ok else 'NOT recovered'}; held-out fit {a}/{b}, fit+flags {a2}/{b2}, rules+flags {a3}/{b3} "
          f"(alu_ana2 --rules: 7/39 over all families, integer part 7/11)")
    return ok

# ------------------------------------------------------------------ frozen float rules on the batch 4 float held-outs
KIND = {"fadd": "add", "fmul": "mul", "fmul16": "mul", "fma": "fma", "fmac": "fma"}
def float_rules(dumps, spec):
    S, rows = rows_of(dumps, spec); rows = [r for r in rows if r["s"]["fam"] in KIND]
    def fields(fam, own):
        """source order (lohi/hilo) chosen on the training rows only: the order whose fields agree with most of them"""
        best = None
        for order in ("lohi", "hilo"):
            F = FL.flt_fields(KIND[fam], order)
            n = sum(1 for t in own for u in own if t is not u and len(t["op"]) == len(u["op"]) and t["shell"] == u["shell"]
                    and FL.predict(F, L.gint(u["op"]), t["q"]) == L.gint(t["op"]))
            if best is None or n > best[0]: best = (n, order, F)
        print(f"    {fam}: order {best[1]} ({best[0]} training pairs reproduced)")
        return best[2]
    a, b = score(rows, fields, "frozen")
    print(f"FLOAT RULES (frozen before scoring): {a}/{b} batch 4 float held-outs byte for byte")

# ------------------------------------------------------------------ loads
def loads(dumps, spec):
    S = json.load(open(spec)); T = {}
    for s in S:
        f = os.path.join(dumps, s["name"] + ".bin")
        if not os.path.exists(f) or s.get("fam") in ("base",): continue
        c, _ = FL.program(f)
        if not c: continue
        N = s.get("n", 8); ops, shell, st, g = FL.parts(c, N); R = FL.regs_of(st)[-N:]
        sti = {i for i, _, _ in st}; e = 0
        for i, x in enumerate(g):
            if not L.is_mem(x) or i in sti: continue
            v = L.gint(x); cnt = L.get(v, L.CNT); C = L.get(v, L.LD_C); tag = L.get(v, L.LD_TAG)
            # which elements does this load fill? the batch 4 shell loads in element order, skipping the dead r_m
            el = [k for k in range(N) if k != s.get("m") or k in s.get("srcs", [])][e:e + cnt]; e += cnt
            reg = R[el[0]] if el and len(R) == N else None
            T.setdefault((L.hexg(x)[:8], cnt, C, tag, reg), []).append(s["name"])
    agree = 0; tot = 0
    for k, v in sorted(T.items(), key=lambda kv: -len(kv[1])):
        print(f"  load {k[0]} count {k[1]:2} C {k[2]} tag {k[3]} -> first element in store register {k[4]}: {len(v)} programs")
        tot += len(v); agree += len(v) * (k[4] is not None and k[2] == k[4] % 8)
    print(f"LOADS: C == store register of the first loaded element (mod 8) in {agree} of {tot} load groups [fit, no hold-out]")

# ------------------------------------------------------------------ numeric check of one run
def check(res, exp):
    try:
        b = open(res, "rb").read(); E = json.load(open(exp)); got = struct.unpack("<1024I", b)
    except Exception as x: print("CHECK UNREADABLE", x); return 4
    tol = E["tol"]; W = E["words"]
    if tol < 0: print("CHECK SKIPPED (no model)"); return 0
    bad = [(i, got[i], W[i], FL.ulps(got[i], W[i])) for i in range(1024) if got[i] != W[i] and FL.ulps(got[i], W[i]) > tol]
    near = sum(1 for i in range(1024) if got[i] != W[i])
    if bad:
        i, g, w, u = bad[0]; print(f"CHECK MISMATCH {len(bad)} words beyond {tol} ulps; first v[{i}] = {g:08x}, expected {w:08x} ({u} ulps)"); return 3
    print(f"CHECK OK 1024 words ({near} within {tol} ulps)"); return 0

# ------------------------------------------------------------------ the new batch
def new_batch(dumps, sd, alu_dumps):
    S = json.load(open(os.path.join(sd, "spec.json"))); pj = open(os.path.join(sd, "predictions.json")).read()
    h = hashlib.sha256(pj.encode()).hexdigest(); want = open(os.path.join(sd, "predictions.sha256")).read().split()[0]
    print(f"predictions.json sha256 {h} {'== registered' if h == want else '!= REGISTERED (' + want + ')'}")
    P = json.loads(pj); prog = {}
    print("== numeric checks")
    for s in S:
        f = os.path.join(dumps, s["name"] + ".bin")
        if os.path.exists(os.path.join(dumps, s["name"] + ".res")):
            print(f"  {s['name']:14}", end=" "); check(os.path.join(dumps, s["name"] + ".res"), os.path.join(sd, s["name"] + ".exp"))
        if os.path.exists(f):
            c, _ = FL.program(f)
            if c: prog[s["name"]] = c
    print(f"== programs found {len(prog)} of {sum(os.path.exists(os.path.join(dumps, s['name'] + '.bin')) for s in S)} dumps")
    print("== pre-registered predictions")
    sc = {}
    for p in P:
        n = p["name"]; s = next(x for x in S if x["name"] == n); c = prog.get(n)
        if c is None: continue
        ops, shell, st, g = FL.parts(c, s.get("n", 8)); res = None
        if p["kind"] == "group":
            v = L.gint(tuple(int.from_bytes(bytes.fromhex(w), "little") for w in p["template"].split()))
            for b in p["setbits"]: v |= 1 << b
            got = L.gint(ops[-1]) if ops else None; res = got == v
            print(f"  {n:14} group {'RIGHT' if res else 'WRONG'}" + ("" if res or got is None else f" bits {[b for b in range(128) if (got ^ v) >> b & 1]}"))
        elif p["kind"] == "form":
            res = bool(ops) and len(ops[-1]) > 1; print(f"  {n:14} form longer than 1 word: {res}")
        elif p["kind"] == "const_index":
            o = ops[-1] if ops else (0,); v = L.gint(o); sl = FL.FLT_SLOTS[p["slot"]]
            got = L.get(v, [b[0] for b in sl]); res = got == p["index"] % 8
            print(f"  {n:14} constant index slot {p['slot']} low 3 bits {got}, predicted {p['index'] % 8}: {'RIGHT' if res else 'WRONG'}")
        elif p["kind"] == "const_word":
            f = os.path.join(dumps, n + ".bin"); hits = []
            for a, m in L.maps(f):
                k = m.find(struct.pack("<I", p["word"]))
                while k >= 0: hits.append((hex(a), hex(len(m)), hex(k))); k = m.find(struct.pack("<I", p["word"]), k + 1)
            res = bool(hits); print(f"  {n:14} constant word {p['word']:08x} in dump: {hits[:4]}")
        elif p["kind"] == "branch":
            new = [x for x in g if not L.is_mem(x) and not FL.is_end(x)]
            has = len(g) > 0 and any(x not in prog.get("base", c) for x in []) if False else None
            print(f"  {n:14} branch predicted {p['want']}: {len(g)} groups, see the diff section")
        elif p["kind"] == "loadC":
            R = FL.regs_of(st); pp = p["p"]
            mem = [i for i, x in enumerate(g) if L.is_mem(x) and i not in {j for j, _, _ in st}]
            Cs = [L.get(L.gint(g[i]), L.LD_C) for i in mem]; want_c = R[pp] % 8 if len(R) > pp else None
            res = want_c in Cs[1:] if len(Cs) > 1 else False
            print(f"  {n:14} load C values {Cs}, store register of element {pp} = {R[pp] if len(R) > pp else None}: {'RIGHT' if res else 'WRONG'}")
        elif p["kind"] == "same_as_b4" and alu_dumps:
            f = os.path.join(alu_dumps, p["ref"] + ".bin")
            if os.path.exists(f): res = FL.program(f)[0] == c; print(f"  {n:14} identical to batch 4 capture: {res}")
        if res is not None: t = sc.setdefault(p["kind"], [0, 0]); t[0] += bool(res); t[1] += 1
    print("  score: " + ", ".join(f"{k} {v[0]}/{v[1]}" for k, v in sc.items()))
    print("== field fits (training) and held-out byte for byte (new rows plus batch 4 rows of the parent family)")
    rows = []
    for s in S:
        if s["name"] in prog and s.get("m") is not None and s["kind"] in ("alu", "cmp", "f16"):
            ops, shell, st, g = FL.parts(prog[s["name"]], s.get("n", 8)); q = quant(s, st)
            if ops and q: rows.append(dict(s=s, op=ops[-1], shell=shell, q=q))
    if alu_dumps:
        _, r4 = rows_of(alu_dumps, os.path.join(os.path.dirname(alu_dumps.rstrip("/")), "spv", "spec.json"))
        for r in r4: r["s"] = dict(r["s"], holdout=False)       # batch 4 rows are training only
        rows += r4
    fits = lambda fam, own: FL.fit([(L.gint(t["op"]), t["q"]) for t in own], ["dst", "a", "b", "c", "d"])[0]
    score(rows, fits, "fit")
    print("== branch / loop families: groups that change with L, fitted against measured body size")
    fam = {}
    for s in S:
        if s["kind"] in ("branch", "loop") and s["name"] in prog: fam.setdefault(s["fam"], []).append(s)
    for f, L_ in fam.items():
        G = {s["name"]: L.groups(prog[s["name"]]) for s in L_}
        ref = min(L_, key=lambda s: s["L"]); rl = sum(len(x) for x in G[ref["name"]])
        print(f"  {f}: " + ", ".join(f"{s['name']} {len(G[s['name']])} groups / {sum(len(x) for x in G[s['name']])} words" for s in L_))
        # groups at the same index whose words differ between variants, same length: candidate offset fields
        tr = [s for s in L_ if not s["holdout"]]
        for idx in range(min(len(G[s["name"]]) for s in L_)):
            col = [G[s["name"]][idx] for s in tr]
            if len({len(x) for x in col}) == 1 and len(set(col)) > 1 and not any(L.is_mem(x) for x in col):
                q = [(L.gint(G[s["name"]][idx]), {"dwords": sum(len(x) for x in G[s["name"]]) - rl, "L": s["L"]}) for s in tr]
                F, const, un = L.find_fields(q, 32 * len(col[0]), ["dwords", "L"])
                print(f"    group {idx}: varies; fit {F}; unexplained {un}")
    print("== optional numbers for FLT-NOTES: run --int-selftest / --float-rules / --loads on batch 4")

# ------------------------------------------------------------------ batch 5 decode (written after the run, FLT-NOTES 5)
# Rules fixed from TRAINING rows only (holdout False), then applied byte for byte to the held-out rows.
# Bit numbers are gint numbers (word 0 = bits 0-31 as a little-endian u32); hexg prints bytes, not big-endian u32s.
NEG = {"A": 47, "C": 52}                         # = fragment 3.3 (and batch 4 fnadd_320 = 47, fnadd_457 = 52)
OPB = {"fadd": (13,), "fsub": (13,), "fmin": (13, 17, 44, 53), "fmax": (13, 17, 44, 48, 53)}
CMP = {"lt": (44, 48, 49), "le": (44, 49), "gt": (49,), "eq": (48,), "ne": ()}   # fcmp_* / fsel compare group [fit]
def put_fields(v, q):
    for n, k in q.items():
        for i, b in enumerate(FL.FLT_SLOTS[n]):
            v = L.put(v, (b[0],), k >> i & 1)
        if k >> len(FL.FLT_SLOTS[n]): return None       # weight 8: no field bit known
    return v
def rule_addlike(s, tmpl):
    a, b = s["srcs"]; hi, lo = max(a, b), min(a, b)
    v = put_fields(tmpl, {"dst": s["m"], "A": hi, "C": lo})
    if v is None: return None
    for bit in (47, 52, 17, 44, 48, 53): v = L.put(v, (bit,), 0)
    for bit in OPB[s["fam"]]: v = L.put(v, (bit,), 1)
    if s["fam"] == "fsub": v = L.put(v, (NEG["A"] if b == hi else NEG["C"],), 1)
    return v
def sel_groups(c, N):
    """(compare group, select group): the last two op groups of a 2-group fsel (word 1 bytes '0838' / '08x8..c0|40')"""
    ops = FL.parts(c, N)[0]
    return (ops[-2], ops[-1]) if len(ops) == 2 else (None, None)
def rule_sel(s, tmpl):   # f(i)<f(j) ? r_k : r_l : select A = r_l (false), C = r_k (true), dst = m
    i, j, k, l = s["srcs"]; return put_fields(tmpl, {"dst": s["m"], "A": l, "C": k})
def rule_cmp(s, tmpl, cond="lt"):
    i, j, k, l = s["srcs"]; v = put_fields(tmpl, {"A": i, "C": j})
    for bit in (44, 48, 49): v = L.put(v, (bit,), int(bit in CMP[cond]))
    return v
def decode5(dumps, sd):
    S = [s for s in json.load(open(os.path.join(sd, "spec.json"))) if not s["optional"]]
    G = {}
    for s in S:
        f = os.path.join(dumps, s["name"] + ".bin")
        if os.path.exists(f): G[s["name"]] = FL.program(f)[0]
    tot = {}
    def rec(fam, ok): t = tot.setdefault(fam, [0, 0]); t[0] += ok; t[1] += 1
    for split in ("train", "held-out"):
        print(f"== {split}: rule applied to a template of the same family and length taken from the TRAINING rows")
        for s in S:
            if s["holdout"] != (split == "held-out") or s["name"] not in G: continue
            fam = s["fam"]; tr = [x for x in S if x["fam"] == fam and not x["holdout"] and x["name"] != s["name"] and x["name"] in G]
            if fam in OPB:
                w = FL.parts(G[s["name"]], 8)[0][-1]
                tm = [FL.parts(G[x["name"]], 8)[0][-1] for x in tr]; tm = [t for t in tm if len(t) == len(w)]
                if not tm: print(f"  {s['name']:12} no training template of length {len(w)}"); rec(fam + "/" + split, 0); continue
                v = rule_addlike(s, L.gint(tm[0])); ok = v == L.gint(w)
                print(f"  {s['name']:12} {'RIGHT' if ok else 'WRONG'}"); rec(fam + "/" + split, ok)
            elif fam == "fsel":
                cg, sg = sel_groups(G[s["name"]], 8)
                if cg is None: print(f"  {s['name']:12} not the 2-group form ({len(FL.parts(G[s['name']], 8)[0])} op groups): WRONG"); rec("fsel/" + split, 0); continue
                T = [sel_groups(G[x["name"]], 8) for x in tr]; T = [t for t in T if t[0] is not None]
                tc = next((t[0] for t in T if len(t[0]) == len(cg)), None); ts = next((t[1] for t in T if len(t[1]) == len(sg)), None)
                okc = tc is not None and rule_cmp(s, L.gint(tc)) == L.gint(cg); oks = ts is not None and rule_sel(s, L.gint(ts)) == L.gint(sg)
                print(f"  {s['name']:12} compare {'RIGHT' if okc else 'WRONG'}, select {'RIGHT' if oks else 'WRONG'}")
                rec("fsel-cmp/" + split, okc); rec("fsel-sel/" + split, oks)
    print("DECODE5: " + ", ".join(f"{k} {v[0]}/{v[1]}" for k, v in sorted(tot.items())))
    print("== constants (fmulk/faddk): slot A value (bits 6, 12, 20) vs the fragment table; negate A = 47")
    for s in S:
        if s["kind"] != "const" or s["name"] not in G: continue
        v = L.gint(FL.parts(G[s["name"]], 8)[0][-1]); A = L.get(v, [6, 12, 20]); B = L.get(v, [22, 32, 38]); C = L.get(v, [14, 21, 25])
        k = abs(s["const"]); idx = FL.FRAG_CONST.get(k)
        print(f"  {s['name']:12} const {s['const']:6} A={A} B={B} C={C} neg47={v >> 47 & 1} table index {idx}"
              + (f" low3 {idx % 8}: {'MATCH' if idx % 8 == A else 'NO'}" if idx is not None else " (not in table)"))

if __name__ == "__main__":
    a = sys.argv[1:]
    if a[0] == "--check": sys.exit(check(a[1], a[2]))
    if a[0] == "--int-selftest": sys.exit(0 if int_selftest(a[1], a[2]) else 1)
    if a[0] == "--float-rules": float_rules(a[1], a[2]); sys.exit(0)
    if a[0] == "--loads": loads(a[1], a[2]); sys.exit(0)
    if a[0] == "--decode5": decode5(a[1], a[2]); sys.exit(0)
    new_batch(a[0], a[1], a[2] if len(a) > 2 else None)
