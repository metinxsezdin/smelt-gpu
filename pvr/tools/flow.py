"""Compare / select / UI ops / control flow (pvr/FLOW-NOTES.md). Vendor bytes are read from the scratchpad at run time;
none are stored here.
  python3 flow.py check  [SP]   rules (fixed on the flt2 fit runs) on fit runs and on held-out batch 5 rows
  python3 flow.py decode FILE.bin [N]  print the op groups of a compute dump with the decoded fields
  python3 flow.py freeze [SP]   write SP/flt2/frozen.json (byte predictions for the 17 blind runs, made from fit dumps
                                only) + sha256. Refuses if it already exists.
  python3 flow.py blind  [SP]   score the blind runs ONCE against frozen.json; refuses if blind_score.txt exists
Bit numbers are gint numbers (word 0 = bits 0-31, little-endian). Fields (FLT-NOTES 5.2, confirmed in flt2):
  float slots A = 6, 12, 20; C = 14, 21, 25; dst = 4, 16, 24."""
import hashlib, json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import flt_lib as FL, alu_lib as L  # noqa: E402

A, C, D = (6, 12, 20), (14, 21, 25), (4, 16, 24)
FCOND = {"lt": (1, 1, 1), "le": (1, 0, 1), "gt": (0, 0, 1), "ge": (0, 1, 1), "eq": (0, 1, 0), "ne": (0, 0, 0)}  # bits 44, 48, 49
CBITS = (44, 48, 49)
def put(v, bits, k):
    if k >> len(bits): raise ValueError("value needs an unknown weight-8 bit")
    for i, b in enumerate(bits): v = L.put(v, (b,), k >> i & 1)
    return v
def get(v, bits): return L.get(v, list(bits))
def hexs(v, n): return L.hexg([(v >> 32 * i) & 0xffffffff for i in range(n)])

# ---------------------------------------------------------------- encoders (template = a fit group of the same form)
def enc_fcmp(t, cond, i, j):   # f32 compare: A = first operand, C = second, condition bits 44/48/49; dst 0 (predicate)
    v = put(put(t, A, i), C, j)
    for b, x in zip(CBITS, FCOND[cond]): v = L.put(v, (b,), x)
    return v
def enc_sel(t, m, k, l):       # select c ? r_k : r_l: dst m, A = l (false), C = k (true); bit 41 copied from template (undecoded)
    return put(put(put(t, D, m), A, l), C, k)
def enc_conv(t, m, s, slot):   # one-source forms: floor/sat read C, fract reads A; dst m
    return put(put(t, D, m), {"A": A, "C": C}[slot], s)
def dec(g):
    v = L.gint(g); return dict(len=len(g), A=get(v, A), C=get(v, C), dst=get(v, D), cond=tuple(v >> b & 1 for b in CBITS),
                               b41=v >> 41 & 1, b90=v >> 90 & 1 if len(g) > 2 else None)

# ---------------------------------------------------------------- data access
def SPd(a): return a[0] if a else FL.SP
def ops(f):
    c, _ = FL.program(f); g = L.groups(c)
    return [x for x in g if not L.is_mem(x) and not (len(x) == 1 and x[0] & 0x1f in (0x1c, 0x1e))], g
def spec(d): return {s["name"]: s for s in json.load(open(os.path.join(d, "spv", "spec.json")))}
def cmpsel(f):
    """(compare group, select group) for the 2-op-group select programs, else None (reported, never dropped silently)"""
    o, g = ops(f)
    return (o[-2], o[-1], len(g)) if len(o) >= 2 else None
def ctl(f):
    """control groups: 1-word groups with low bits 0x1c / 0x1e, with byte offsets"""
    c, _ = FL.program(f); g = L.groups(c); off = 0; out = []
    for x in g:
        if len(x) == 1 and x[0] & 0x1f in (0x1c, 0x1e): out.append((off, x[0]))
        off += 4 * len(x)
    return out, off

FIT = "flt2/fit"
def templates(sp):
    d = os.path.join(sp, FIT, "out"); T = {}
    cs = cmpsel(os.path.join(d, "sel_base.bin")); T["cmp2"], T["sel"] = L.gint(cs[0]), L.gint(cs[1])
    T["cmp3"] = L.gint(cmpsel(os.path.join(d, "sel_j2.bin"))[0])
    for n in ("floor_01", "fract_23", "sat_32"): T[n] = L.gint(ops(os.path.join(d, n + ".bin"))[0][-1])
    for c in ("le", "gt"): T["ucmp_" + c] = ops(os.path.join(d, f"uc_{c}.bin"))[0][-2:]
    T["icmp_gt"] = ops(os.path.join(d, "ic_gt.bin"))[0][-2:]
    return T
def cmp_len_rule(j): return 3 if j in (1, 2) else 2      # [fit: sel_j2, fsel_60175 (j=1) 3 words; j = 0, 3, 4, 5 two words]

# ---------------------------------------------------------------- check: fit runs and batch 5 held-out rows
def check(sp):
    T = templates(sp); d = os.path.join(sp, FIT); S = spec(d); R = {}
    def rec(k, ok): r = R.setdefault(k, [0, 0]); r[0] += ok; r[1] += 1
    for n, s in S.items():
        if "q" not in s or s["fam"] == "selm1": continue
        q = s["q"]; cs = cmpsel(os.path.join(d, "out", n + ".bin"))
        if s.get("typ") != "f": continue
        cg, sg, ng = cs; t = T["cmp3"] if len(cg) == 3 else T["cmp2"]
        okc = enc_fcmp(t, s["cond"], q["i"], q["j"]) == L.gint(cg); rec("fit f32 compare (form given)", okc)
        rec("fit compare length rule", cmp_len_rule(q["j"]) == len(cg))
        oks = enc_sel(T["sel"], q["m"], q["k"], q["l"]) == L.gint(sg); rec("fit select (bit 41 from template)", oks)
        if not (okc and oks): print(f"  fit {n}: compare {okc} select {oks} groups {ng} {dec(sg)}")
    # held-out: batch 5 fsel/fcmp rows (other base rows; never used to fix the rules above)
    d5 = os.path.join(sp, "flt"); S5 = spec(d5)
    for n, s in S5.items():
        if s["fam"] not in ("fsel", "fcmp") or s.get("optional"): continue
        m, (i, j, k, l) = s["m"], s["srcs"]; cond = n.split("_")[1] if s["fam"] == "fcmp" else "lt"
        cs = cmpsel(os.path.join(d5, "out", n + ".bin")); cg, sg, ng = cs
        if m == 1: print(f"  held-out {n}: m=1 8-group form (registers renamed): not scored by field rules, shape only"); rec("held-out m=1 shape: more than 2 op groups (moves)", len(ops(os.path.join(d5, 'out', n + '.bin'))[0]) > 2); continue
        t = T["cmp3"] if len(cg) == 3 else T["cmp2"]
        okc = enc_fcmp(t, cond, i, j) == L.gint(cg); oks = enc_sel(T["sel"], m, k, l) == L.gint(sg)
        oks_f = enc_sel(T["sel"], m, k, l) & ~(1 << 41) == L.gint(sg) & ~(1 << 41)
        rec("held-out f32 compare (form given)", okc); rec("held-out compare length rule", cmp_len_rule(j) == len(cg))
        rec("held-out select byte for byte", oks); rec("held-out select except bit 41", oks_f)
        if not (okc and oks): print(f"  held-out {n}: compare {okc} select {oks} (fields except 41: {oks_f}) {dec(cg)} {dec(sg)}")
    for k, (a, b) in R.items(): print(f"{k:40} {a}/{b}")
    return R

# ---------------------------------------------------------------- blind: predictions frozen before any blind dump is read
def predict_blind(sp):
    T = templates(sp); S = spec(os.path.join(sp, "flt2", "blind")); P = {}
    for n, s in S.items():
        f = s["fam"]; q = s.get("q")
        if f in ("sel", "fcond"):
            ln = cmp_len_rule(q["j"]); t = T["cmp3"] if ln == 3 else T["cmp2"]
            P[n] = dict(kind="cmpsel", cmp=hexs(enc_fcmp(t, s["cond"], q["i"], q["j"]), ln), sel=hexs(enc_sel(T["sel"], q["m"], q["k"], q["l"]), 2))
        elif f == "selm1": P[n] = dict(kind="shape", op_groups=">2")
        elif f in ("ucond", "icond"):   # [guess] same groups as the fit run of the same condition, operand fields not decoded
            key = ("ucmp_" if f == "ucond" else "icmp_") + s["cond"]; P[n] = dict(kind="groups_same_as_fit", groups=[L.hexg(x) for x in T[key]], note="register fields of the integer compare not decoded: expected WRONG unless unchanged")
        elif f == "floor": P[n] = dict(kind="group", g=hexs(enc_conv(T["floor_01"], s["m"], s["srcs"][0], "C"), 2))
        elif f == "fract": P[n] = dict(kind="group", g=hexs(enc_conv(T["fract_23"], s["m"], s["srcs"][0], "A"), 3))
        elif f == "sat": P[n] = dict(kind="group", g=hexs(enc_conv(T["sat_32"], s["m"], s["srcs"][0], "C"), 3))
        elif f == "br": P[n] = dict(kind="ctl", jumps=s["T"] >= 8, rule="then body >= 8 stores: control groups (1c..1804 style) appear; else predicated (bit 90)")
    return P
def freeze(sp):
    f = os.path.join(sp, "flt2", "frozen.json")
    if os.path.exists(f): sys.exit("frozen.json exists: rules are frozen")
    P = predict_blind(sp); j = json.dumps(P, indent=0, sort_keys=True); open(f, "w").write(j)
    h = hashlib.sha256(j.encode()).hexdigest(); open(f + ".sha256", "w").write(h + "\n"); print(f"{len(P)} predictions frozen, sha256 {h}")
def blind(sp):
    o = os.path.join(sp, "flt2", "blind_score.txt"); f = os.path.join(sp, "flt2", "frozen.json")
    if os.path.exists(o): sys.exit("already scored: " + open(o).read())
    j = open(f).read(); assert hashlib.sha256(j.encode()).hexdigest() == open(f + ".sha256").read().strip(), "frozen.json changed"
    P = json.loads(j); d = os.path.join(sp, "flt2", "blind", "out"); lines = []; tot = [0, 0]
    for n, p in sorted(P.items()):
        fn = os.path.join(d, n + ".bin")
        if not os.path.exists(fn): lines.append(f"{n:14} NO DUMP"); continue
        o_, g = ops(fn)
        if p["kind"] == "cmpsel": ok = len(o_) >= 2 and L.hexg(o_[-2]) == p["cmp"] and L.hexg(o_[-1]) == p["sel"]; got = [L.hexg(x) for x in o_[-2:]]
        elif p["kind"] == "shape": ok = len(o_) > 2; got = len(o_)
        elif p["kind"] == "groups_same_as_fit": got = [L.hexg(x) for x in o_[-2:]]; ok = got == p["groups"]
        elif p["kind"] == "group": got = L.hexg(o_[-1]); ok = got == p["g"]
        elif p["kind"] == "ctl": c, _ = ctl(fn); got = [hex(w) for _, w in c]; ok = (any(w & 0xff == 0x1c and w >> 8 & 0xff not in (0x03, 0x07, 0x0b, 0x0f) for _, w in c)) == p["jumps"]
        tot[0] += ok; tot[1] += 1; lines.append(f"{n:14} {'RIGHT' if ok else 'WRONG'}  want {p.get('cmp', p.get('g', p.get('groups', p.get('jumps', p.get('op_groups')))))} {p.get('sel', '')} got {got}")
    lines.append(f"BLIND compute {tot[0]}/{tot[1]}"); open(o, "w").write("\n".join(lines) + "\n"); print("\n".join(lines))

if __name__ == "__main__":
    a = sys.argv[1:]
    if not a: print(__doc__); sys.exit(2)
    if a[0] == "check": check(SPd(a[1:]))
    elif a[0] == "freeze": freeze(SPd(a[1:]))
    elif a[0] == "blind": blind(SPd(a[1:]))
    elif a[0] == "decode":
        o_, g = ops(a[1])
        for x in o_: print(L.hexg(x), dec(x))
        print("control:", [(off, hex(w)) for off, w in ctl(a[1])[0]])

# ---------------------------------------------------------------- fragment (captri va dumps; program at the fragment slot)
FSLOT = {"uni": 0xe000249680, "var": 0xe000249600}   # [meas] fit dumps: address of the shader program per form
def fprog(p, a):
    import frag_fields as FF
    ws = FF.words(FF.load_dump(p), a, 128) or []; g, c = [], []
    for x in ws:
        c.append(x)
        if x >> 31: g.append(c); c = []
    out = []
    for x in g:
        if all(v == 0 for v in x): break
        out.append(" ".join(f"{v:08x}" for v in x))
    return out
def ffreeze(sp):
    f = os.path.join(sp, "flt2", "frozen_frag.json")
    if os.path.exists(f): sys.exit("frozen_frag.json exists")
    S = json.load(open(os.path.join(sp, "flt2", "fblind", "spec.json"))); P = {}
    for s in S:   # rule [fit, 8 runs]: the +-0.5 bodies fold; every if/else is the select program of its condition kind
        P[s["name"]] = fprog(os.path.join(sp, "flt2", "frag", "out", f"fr_sel_{s['cond']}.va.ta3d"), FSLOT[s["cond"]])
    j = json.dumps(P, indent=0, sort_keys=True); open(f, "w").write(j)
    h = hashlib.sha256(j.encode()).hexdigest(); open(f + ".sha256", "w").write(h + "\n"); print(f"{len(P)} fragment predictions frozen, sha256 {h}")
def fblind(sp):
    o = os.path.join(sp, "flt2", "fblind_score.txt"); f = os.path.join(sp, "flt2", "frozen_frag.json")
    if os.path.exists(o): sys.exit("already scored: " + open(o).read())
    j = open(f).read(); assert hashlib.sha256(j.encode()).hexdigest() == open(f + ".sha256").read().strip()
    P = json.loads(j); S = {s["name"]: s for s in json.load(open(os.path.join(sp, "flt2", "fblind", "spec.json")))}; L_ = []; t = [0, 0]
    for n, want in sorted(P.items()):
        got = fprog(os.path.join(sp, "flt2", "fblind", "out", n + ".va.ta3d"), FSLOT[S[n]["cond"]]); ok = got == want
        t[0] += ok; t[1] += 1; L_.append(f"{n:16} {'RIGHT' if ok else 'WRONG'} ({len(got)} groups)")
    L_.append(f"BLIND fragment {t[0]}/{t[1]}"); open(o, "w").write("\n".join(L_) + "\n"); print("\n".join(L_))
if __name__ == "__main__" and sys.argv[1:2] == ["ffreeze"]: ffreeze(SPd(sys.argv[2:]))
if __name__ == "__main__" and sys.argv[1:2] == ["fblind"]: fblind(SPd(sys.argv[2:]))

# ---------------------------------------------------------------- flt3: fragment compare + select (FLOW-NOTES 9)
def fsegs(p, a0=0xe000249600, n=256):
    """non-zero segments [(addr, groups)] of the fragment code page; the uniform-condition programs are at 0x..9680,
    the varying ones at 0x..9600 (0x..9600 holds a 4-group stub when 0x..9680 is used) [meas]"""
    import frag_fields as FF
    ws = FF.words(FF.load_dump(p), a0, n); S = []; i = 0
    while i < n:
        if ws[i] == 0: i += 1; continue
        st = i; g, c = [], []
        while i < n and not (ws[i] == 0 and not c):
            c.append(ws[i]); i += 1
            if c[-1] >> 31: g.append(c); c = []
        S.append((a0 + 4 * st, g))
    return S
def fmain(p):
    S = fsegs(p); return (S[1] if len(S) > 1 else S[0])[1]
def cmpgroup(g):
    """the f32 compare group: first 2-word group whose word 1 has bit 13 (45) set and bits 35/43 (`..08`, `..28`)"""
    for x in g:
        if len(x) == 2 and x[1] >> 11 & 1 and x[1] >> 31 and not x[1] & 0x7f000000: return x   # word 1 bit 43 set (bit 45 is clear in the register-register form)
def setcond(x, cond):
    w = x[1]
    for b, v in zip(CBITS, FCOND[cond]): w = w & ~(1 << (b - 32)) | v << (b - 32)
    return [x[0], w]
def f3pred(sp):
    d = os.path.join(sp, "flt3"); fit = {s["name"]: s for s in json.load(open(os.path.join(d, "fit", "spec.json")))}
    P = {}
    for s in json.load(open(os.path.join(d, "blind", "spec.json"))):
        n = s["name"]
        if s["kind"] == "cmp":   # template: a fit run with the same operand pair, any condition; condition bits replaced
            t = next((m for m, f in fit.items() if f["kind"] == "cmp" and (f["a"], f["b"]) == (s["a"], s["b"])), "k_K2")   # k_K7: index of 7.0 unknown, expected WRONG
            g = fmain(os.path.join(d, "fit", "out", t + ".va.ta3d")); P[n] = dict(kind="cmp", want=["%08x" % v for v in setcond(cmpgroup(g), s["cond"])], tmpl=t)
        elif s["kind"] == "sel":  # structure: same group count as the fit select with the same channel count
            t = next(m for m, f in fit.items() if f["kind"] == "sel" and f["n"] == s["n"])
            P[n] = dict(kind="ngroups", want=len(fmain(os.path.join(d, "fit", "out", t + ".va.ta3d"))), tmpl=t)
        elif s["kind"] == "icmp": P[n] = dict(kind="ngroups", want=len(fmain(os.path.join(d, "fit", "out", "i_slt.va.ta3d"))), tmpl="i_slt")
        elif s["kind"] == "tex": P[n] = dict(kind="ngroups", want=len(fmain(os.path.join(d, "fit", "out", "x_var.va.ta3d"))), tmpl="x_var")
    return P
def f3freeze(sp):
    f = os.path.join(sp, "flt3", "frozen.json")
    if os.path.exists(f): sys.exit("frozen")
    j = json.dumps(f3pred(sp), indent=0, sort_keys=True); open(f, "w").write(j)
    h = hashlib.sha256(j.encode()).hexdigest(); open(f + ".sha256", "w").write(h + "\n"); print("frozen", h)
def f3blind(sp):
    o = os.path.join(sp, "flt3", "blind_score.txt"); f = os.path.join(sp, "flt3", "frozen.json")
    if os.path.exists(o): sys.exit("already scored: " + open(o).read())
    j = open(f).read(); assert hashlib.sha256(j.encode()).hexdigest() == open(f + ".sha256").read().strip()
    L_ = []; t = [0, 0]
    for n, p in sorted(json.loads(j).items()):
        g = fmain(os.path.join(sp, "flt3", "blind", "out", n + ".va.ta3d"))
        got = ["%08x" % v for v in (cmpgroup(g) or [])] if p["kind"] == "cmp" else len(g)
        ok = got == p["want"]; t[0] += ok; t[1] += 1; L_.append(f"{n:14} {'RIGHT' if ok else 'WRONG'} want {p['want']} got {got}")
    L_.append(f"BLIND flt3 {t[0]}/{t[1]}"); open(o, "w").write("\n".join(L_) + "\n"); print("\n".join(L_))
def f3check(sp):   # fit: condition rule on every fit compare (template = c_lt of the same pair)
    d = os.path.join(sp, "flt3", "fit"); S = json.load(open(os.path.join(d, "spec.json"))); ok = n = 0
    for s in S:
        if s["kind"] != "cmp" or s["name"].startswith("k_"): continue   # k_: the constant changes word 0/1 (not a condition test)
        g = cmpgroup(fmain(os.path.join(d, "out", s["name"] + ".va.ta3d")))
        tn = next(x["name"] for x in S if x["kind"] == "cmp" and (x["a"], x["b"]) == (s["a"], s["b"]) and x["name"] != s["name"]) if s["name"].startswith("c_") else "k_K2"
        t = cmpgroup(fmain(os.path.join(d, "out", tn + ".va.ta3d")))
        r = g is not None and setcond(t, s["cond"])[1] == g[1]; ok += r; n += 1
        if not r: print("  fit", s["name"], g)
    print(f"fit fragment condition word (word 1 from the same pair's lt run): {ok}/{n}")
for _c, _f in (("f3freeze", f3freeze), ("f3blind", f3blind), ("f3check", f3check)):
    if __name__ == "__main__" and sys.argv[1:2] == [_c]: _f(SPd(sys.argv[2:]))
