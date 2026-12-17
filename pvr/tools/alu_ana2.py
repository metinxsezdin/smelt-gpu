"""Second pass over the ALU capture batch, AFTER the pre-registered alu_ana.py was run unchanged (17 of 39, see
ISA-ALU-NOTES.md "Batch 4 results"). Everything this file changes against alu_ana.py is post hoc: the changes were made
after looking at the captured groups (including held-out ones). Held-out shaders are still never used in a fit.
python3 alu_ana2.py DUMPDIR SPEC.json [--pool]

Fixes against alu_ana.py:
 F1 op group: alu_ana.py took the last non-memory group of the program; in every shader that ends with the extra end
    group 1c0b0080 that IS the end group, so 'RIGHT' there meant nothing. Here: the op group = the last non-memory group
    between the last load and the final store (stores = the last memory groups summing to N), end groups never count.
 F2 sources of commutative ops: the vendor writes the smaller register to the first source field (a = lo, b = hi).
 F3 template: the group form (1/2/3 words) and some flag bits depend on the shell, and the shell is fixed by m (r_m is
    dead, so the loads split around it). The template is a training group with the same length and the same memory
    groups (load/store hex); else any training group of the same length.
 F4 fields: fitted on ALL training groups of the family with that length (alu_ana.py used only the first length seen).
    With --pool, integer families iadd/iadd16/isub/imad/imul/iaddk share register fields per group length, and float
    fadd/fnadd/faadd/fneg/fabs/faddk, fmul/fmul16/fnmul/fmulk, fma/fmac do as well (the value bits only)."""
import json, os, sys, glob
import alu_lib as L
from alu_ana import store_regs

COMM = {"iadd", "iadd16", "fadd", "fmul", "fmul16", "imul", "fnadd", "faadd", "fnmul", "dup"}
POOL = {"iadd": "I", "iadd16": "I", "isub": "I", "imul": "M", "iaddk": "I", "fadd": "FA", "fnadd": "FA", "faadd": "FA",
        "fmul": "FM", "fmul16": "FM", "fnmul": "FM", "fma": "FF", "fmac": "FF", "imad": "IM"}

def parts(code, N):
    g = L.groups(code); mem = [i for i, x in enumerate(g) if L.is_mem(x)]
    st = store_regs(g, 0, N); sti = [i for i, _, _ in st]
    loads = [i for i in mem if i not in sti]
    lo = max(loads) if loads else -1
    ops = [g[i] for i in range(lo + 1, sti[0]) if not L.is_mem(g[i]) and not (g[i][0] & 0xff == 0x1c and len(g[i]) == 1)]
    shell = tuple(L.hexg(g[i]) for i in mem)
    return ops, shell, st

def quant(s, st):
    R = []
    for _, r, c in st: R += [r + k for k in range(c)]
    q = {"dst": R[s["m"]]}
    src = [R[k] for k in s["srcs"]]
    if s["fam"] in COMM and len(src) >= 2: src[:2] = sorted(src[:2])
    if s["fam"] in ("fma", "fmac", "fmap", "imad") and len(src) == 3: src[:2] = sorted(src[:2])
    for n, v in zip("abc", src): q[n] = v
    return q

def load(dumps, spec):
    S = json.load(open(spec)); P = {}
    for f in sorted(glob.glob(os.path.join(dumps, "*.bin"))):
        c, w = L.program(f)
        if c: P[os.path.basename(f)[:-4]] = c
    rows = []
    for s in S:
        if s["fam"] in ("base", "mov", "dup") or s["name"] not in P: continue
        ops, shell, st = parts(P[s["name"]], s.get("n", 8))
        if not ops: continue
        rows.append(dict(s=s, op=ops[-1], nops=len(ops), shell=shell, q=quant(s, st)))
    return S, rows

# Integer register fields as written down BEFORE this batch (ISA-ALU-NOTES.md sections 1-2), plus bit 40 = weight 8
# of the first source (found by the training fit of iadd16_2_13_10, post hoc) and bit 36 = weight 8 of the second.
INT_FIELDS = {"dst": [[19], [41], [53], [59]], "a": [[15], [38], [37], [40]], "b": [[6], [16], [17], [36]]}
INT_FAMS = {"iadd", "iadd16", "isub", "dup"}
# mul (ISA-ALU-NOTES batch 3, written down before this batch): a = 42, 61, 57, 74; imad = the mul fields plus c in the
# add's first-source field (15, 38, 37): this one is a training fit of THIS batch (6 imad groups), post hoc.
MUL_FIELDS = {"dst": INT_FIELDS["dst"], "a": [[42], [61], [57], [74]], "b": INT_FIELDS["b"]}
MAD_FIELDS = dict(MUL_FIELDS, c=[[15], [38], [37]])

def fit(train, names, fam=None):
    """Fields per name, each fitted on the training rows that have that name (alu_ana.py needed all names in all rows).
    With --rules, integer families take INT_FIELDS instead of a fit."""
    if RULES and fam in INT_FAMS: return INT_FIELDS, []
    if RULES and fam == "imul": return MUL_FIELDS, []
    if RULES and fam == "imad": return MAD_FIELDS, []
    F = {}; unexp = set()
    for n in names:
        tr = [r for r in train if n in r["q"]]
        if len(tr) < 2: continue
        f, const, u = L.find_fields([(L.gint(r["op"]), r["q"]) for r in tr], len(tr[0]["op"]) * 32, [n])
        F.update(f); unexp |= set(u)
    return F, sorted(unexp)
RULES = FLAGS = False

def main(dumps, spec, pool=False):
    S, rows = load(dumps, spec); tot = {}
    for fam in dict.fromkeys(r["s"]["fam"] for r in rows):
        mine = [r for r in rows if r["s"]["fam"] == fam]
        key = POOL.get(fam, fam) if pool else fam
        for r in [r for r in mine if r["s"]["holdout"]]:
            ln = len(r["op"])
            tr = [t for t in rows if (POOL.get(t["s"]["fam"], t["s"]["fam"]) if pool else t["s"]["fam"]) == key
                  and not t["s"]["holdout"] and len(t["op"]) == ln]
            own = [t for t in tr if t["s"]["fam"] == fam]
            ok = False; why = ""
            if not own: why = f"no training group of length {ln} words in the family"
            else:
                names = [n for n in ("dst", "a", "b", "c") if n in r["q"]]
                F, unexp = fit(tr, names, fam)
                tm = next((t for t in own if t["shell"] == r["shell"]), own[0])
                from alu_ana import predict
                v = predict(F, L.gint(tm["op"]), r["q"])
                want = L.gint(r["op"])
                if FLAGS and v is not None and fam in INT_FAMS | {"imul", "imad", "iaddk", "ineg"}:
                    # post hoc shell rule (51 of 51 / 30 of 31 integer groups, held-out ones included in that count)
                    v = L.put(v, (18,), int(r["shell"][-1].startswith("4e84")))
                    if ln == 3: v = L.put(v, (87,), int(r["shell"][0].startswith("4ec1")))
                if v is None: why = "a needed value bit has no fitted group bit"
                elif v == want: ok = True
                else: why = f"bits {[b for b in range(ln * 32) if (v ^ want) >> b & 1]} (template {tm['s']['name']}, same shell {tm['shell'] == r['shell']})"
            t = tot.setdefault(fam, [0, 0]); t[0] += ok; t[1] += 1
            print(f"{fam:8} {r['s']['name']:20} {'RIGHT' if ok else 'WRONG ' + why}")
    a = sum(v[0] for v in tot.values()); b = sum(v[1] for v in tot.values())
    print("per family held-out right/total: " + ", ".join(f"{k} {v[0]}/{v[1]}" for k, v in tot.items()))
    print(f"TOTAL held-out right {a} of {b}")

def fields(dumps, spec, pool=True):
    """Print the fields found per (pool, length) on training groups only."""
    S, rows = load(dumps, spec); seen = {}
    for r in rows:
        if r["s"]["holdout"]: continue
        seen.setdefault((POOL.get(r["s"]["fam"], r["s"]["fam"]) if pool else r["s"]["fam"], len(r["op"])), []).append(r)
    for (k, ln), tr in sorted(seen.items()):
        names = [n for n in ("dst", "a", "b", "c") if any(n in t["q"] for t in tr)]
        F, unexp = fit(tr, names)
        print(f"{k:6} {ln} words, {len(tr)} training groups: " + "; ".join(f"{n} {b}" for n, b in F.items()) + f"; unexplained {unexp}")

if __name__ == "__main__":
    RULES = "--rules" in sys.argv; FLAGS = "--flags" in sys.argv
    if "--fields" in sys.argv: fields(sys.argv[1], sys.argv[2], "--pool" in sys.argv)
    else: main(sys.argv[1], sys.argv[2], "--pool" in sys.argv)
