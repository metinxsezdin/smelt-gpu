"""Analysis of the ALU capture batch (alu_gen.py / alu_capture.sh). See ISA-ALU-NOTES.md.
python3 alu_ana.py DUMPDIR SPEC.json   -> fields per family, held-out byte-for-byte predictions (right/total)
python3 alu_ana.py --memisa            -> the same machinery on the memisa captures (pipeline test, see the notes)

Method (fixed before the captures exist):
1. Program = the copy found through the PDS data words (alu_lib.program); +0x14 of the PDS block is printed as T.
2. Registers: every shader stores o0..o7 with one (or more) store groups. Element k of a store group with data field
   (bits 25,26 + unknown higher bits) is register base+k. Outputs k != m are the loaded r_k unchanged, so register(r_k) =
   register of store element k. The unknown high bits of the base are searched: the analysis takes base = low bits + 4h
   for the h (0..3) that leaves the fewest unexplained bits over the TRAINING shaders, and says which h it used.
3. Op groups = groups that are not in the baseline shader 'base' (compared as hex strings), excluding memory groups.
4. Field search (alu_lib.find_fields) over the training shaders of a family, on the LAST op group (the one writing o_m),
   with quantities dst = reg(o_m), a/b/c = reg(r_i), reg(r_j), reg(r_k), lo/hi = sorted(a, b), K = constant (if any).
5. Held-out shaders (spec 'holdout'): take the first training group of the family, put the held-out values into the found
   fields, compare all bytes with the captured group. A field bit that was never seen set in training cannot be
   predicted; such cases are counted as wrong and marked."""
import json, os, sys
import alu_lib as L

def store_regs(g, base_hi=0, N=8):
    """[(group index, first register, count)]: the LAST memory groups whose counts sum to N (the stores of o_0..o_N-1;
    loads and stores are not told apart by a decoded bit). first register = data field (bits 25,26) + 4 * base_hi."""
    mem = [i for i, x in enumerate(g) if L.is_mem(x)]
    out = []; n = 0
    for i in reversed(mem):
        v = L.gint(g[i]); c = L.get(v, L.CNT)
        out.insert(0, (i, L.get(v, L.ST_DATA) + 4 * base_hi, c)); n += c
        if n >= N: break
    return out

def regmap(g, base_hi, N=8):
    """element k of the stored outputs -> register (consecutive registers per store group)."""
    R = []
    for i, r, c in store_regs(g, base_hi, N): R += [r + k for k in range(c)]
    return R[-N:] if len(R) >= N else None

def samples(P, S, fam, base_hi, train):
    base = P.get("base"); common = {L.hexg(x) for x in L.groups(base[0])} if base else set()
    out = []
    for s in S:
        if s["fam"] != fam or s["holdout"] == train or s["name"] not in P: continue
        g = L.groups(P[s["name"]][0]); R = regmap(g, base_hi, s.get("n", 8))
        if R is None: continue
        ops = [x for x in g if not L.is_mem(x) and L.hexg(x) not in common]
        if not ops: continue
        q = {"dst": R[s["m"]]}
        for n, k in zip("abc", s["srcs"]): q[n] = R[k]
        if len(s["srcs"]) >= 2: q["lo"], q["hi"] = sorted((q["a"], q["b"]))
        if isinstance(s.get("const"), int): q["K"] = s["const"]
        out.append((s["name"], ops, q))
    return out

def predict(F, tmpl, q):
    """Put the values q into the fields F of tmpl. None if a needed value bit has no known group bit, or if one group bit
    is claimed by two quantities with different values (field not separated by the training data)."""
    v = tmpl; set_ = {}
    for n, bits in F.items():
        if n not in q: continue
        for s in range(max(q[n].bit_length(), len(bits))):
            if s >= len(bits) or not bits[s]:
                if q[n] >> s & 1: return None
                continue
            for p in bits[s]:
                b = q[n] >> s & 1
                if set_.setdefault(p, b) != b: return None
                v = L.put(v, (p,), b)
    return v

FITS = {}
def family(P, S, fam):
    par = next((s.get("parent") for s in S if s["fam"] == fam), None)
    best = None
    for h in range(4):
        tr = samples(P, S, fam, h, True)
        if not tr: return None
        n = len(tr[0][1][-1]) * 32
        same = [t for t in tr if len(t[1][-1]) == len(tr[0][1][-1])]
        F, const, unexp = L.find_fields([(L.gint(t[1][-1]), t[2]) for t in same], n, list(same[0][2]))
        if par in FITS and len(FITS[par][3][0][1][-1]) == len(same[0][1][-1]):
            # register fields from the parent family (same group length); own fit only adds value bits the parent lacks
            PF = FITS[par][1]; F = {k: [PF.get(k, [])[i] if i < len(PF.get(k, [])) and PF[k][i] else (b[i] if i < len(b) else None)
                                        for i in range(max(len(b), len(PF.get(k, []))))] for k, b in {k: F.get(k, []) for k in PF}.items()}
        if best is None or len(unexp) < len(best[2]): best = (h, F, unexp, same, const)
    h, F, unexp, tr, const = best; FITS[fam] = best
    print(f"== {fam}: {len(tr)} training shaders, op groups per shader {sorted({len(t[1]) for t in tr})}, base high part h={h}" + (f", fields from {par}" if par else ""))
    for n, b in F.items(): print(f"   {n:4} value bit -> group bits {b}")
    print(f"   unexplained bits {unexp}")
    ok = tot = 0
    for name, ops, q in samples(P, S, fam, h, False):
        tot += 1; want = L.gint(ops[-1])
        if len(ops[-1]) != len(tr[0][1][-1]): print(f"   {name}: WRONG (group length {len(ops[-1])} words)"); continue
        v = predict(F, L.gint(tr[0][1][-1]), q)
        if v == want: ok += 1; print(f"   {name}: RIGHT")
        else: print(f"   {name}: WRONG" + (" (a needed field bit was never seen, or is not separated)" if v is None else f", bits {[b for b in range(len(ops[-1]) * 32) if (v ^ want) >> b & 1]}"))
    return ok, tot

def constants(P, S):
    """Where do the integer constants of iaddk live? Search every dump map for each K as a 32-bit word."""
    for s in S:
        if s["fam"] != "iaddk" or s["name"] not in P or not P[s["name"]][2]: continue
        K = s["const"].to_bytes(4, "little"); hits = [(hex(a), hex(m.find(K))) for a, m in L.maps(P[s["name"]][2]) if K in m]
        print(f"   const {s['const']:#x} ({s['name']}): found as 32-bit word in {hits[:3] or 'no map'}")

def main(dumps, spec):
    S = json.load(open(spec))
    if os.path.isdir(dumps):
        import glob; P = {}
        for f in sorted(glob.glob(os.path.join(dumps, "*.bin"))):
            c, w = L.program(f)
            if c: P[os.path.basename(f)[:-4]] = (c, w, f)
    else: P = {l.split()[0]: (bytes.fromhex(l.split()[1]), [0] * 8, None) for l in open(dumps)}
    print(f"{len(P)} of {len(S)} programs found")
    for s in S[:1] + [x for x in S if x["fam"] in ("mov", "dup")]:
        if s["name"] in P:
            c, w, _ = P[s["name"]]; print(f"-- {s['name']} T={w[5]} m={s['m']} srcs={s['srcs']}"); L.dis.dis(c)
    tot = [0, 0]
    for fam in dict.fromkeys(s["fam"] for s in S):
        if fam in ("base", "mov", "dup"): continue
        r = family(P, S, fam)
        if r: tot[0] += r[0]; tot[1] += r[1]
    print("constants:"); constants(P, S)
    print(f"TOTAL held-out right {tot[0]} of {tot[1]} (op groups, byte for byte)")

def memisa():
    """Pipeline test on memisa: same finder, store-register and field-search code. The memisa shaders store ONE value, so
    only dst can be searched: dst = store data field; programs nld_2..8 + op_add train, the rest is held out (field only)."""
    d = L.scratch("memisa"); P = L.load_dir(d + "/out")
    C = {l.split()[0]: bytes.fromhex(l.split()[1]) for l in open(d + "/codes.txt")}
    print(f"finder: {sum(P[n][0] == C[n] for n in C if n in P)} of {len(C)} programs equal to codes.txt")
    train = {f"nld_{k}" for k in range(2, 9)} | {"op_add", "nst_8"}
    rows = {}
    for n in P:
        g = L.groups(P[n][0]); st = store_regs(g)
        if not st: continue
        alu = [x for x in g[:st[-1][0]] if not L.is_mem(x) and len(x) in (2, 3) and (x[0] >> 8 & 0xff) in (0x4c, 0x4e, 0x2c, 0xcc, 0x8c)]
        if n.startswith("nst_") and n != "nst_1":
            # x+0 .. x+n-1: the add groups after the load, in program order, write elements 1 .. n-1
            first = [i for i, x in enumerate(g) if L.is_mem(x)][0]
            adds = [x for x in g[first:st[-1][0]] if not L.is_mem(x) and len(x) in (2, 3)]
            for k, x in enumerate(adds): rows.setdefault((L.hexg(x), st[-1][1] + k + 1), []).append(n)
        elif n.startswith(("nld_", "str_", "srm_")) or n in ("op_add", "op_sub", "op2_add", "op2_sub", "bind3"):
            if n == "nld_1" or not alu or (alu[-1][0] >> 8 & 0xff) == 0x4e: continue
            rows.setdefault((L.hexg(alu[-1]), st[-1][1]), []).append(n)
    grp = lambda h: L.gint(L.dis.groups(bytes.fromhex(h.replace(" ", "")))[0][0])
    tr = [(grp(k[0]) & (1 << 64) - 1, {"dst": k[1]}) for k, v in rows.items() if set(v) & train]
    F, const, unexp = L.find_fields(tr, 64, ["dst"])
    print(f"dst from {len(tr)} distinct training groups (nld_2..8, op_add, nst_8): {F}")
    ok = tot = 0
    for k, v in rows.items():
        if set(v) & train: continue
        x = grp(k[0]); tot += 1; F1 = F.get("dst", [])
        if k[1] >> len(F1): print("   CANNOT", v[0], "value", k[1], "needs a bit never seen"); continue
        got = sum(((x >> b[0]) & 1) << s for s, b in enumerate(F1) if b)
        ok += got == k[1]
        if got != k[1]: print("   WRONG", v[0], hexg_ := k[0], got, k[1])
    print(f"held-out (dst field only, distinct groups): {ok} of {tot}")

def synthetic(spec):
    """Pipeline test without captures: fake programs built from the decoded forms (load nld_8-like count 8, the 8-byte add
    with DST/SRC_A/SRC_B, store count 8 with data field 0). Only iadd/isub/imad families get an op group; the
    analysis must find the fields and predict all held-out groups."""
    import tempfile
    LD = bytes.fromhex("4e8905001e020c1880118000000200 80".replace(" ", ""))
    ST = bytes.fromhex("4e450400180e0818f011800000020080"); END = bytes.fromhex("1c0b00801c030080")
    ADD = L.dis.H("404c981000229081")
    S = json.load(open(spec)); f = tempfile.NamedTemporaryFile("w", suffix=".txt", delete=False)
    for x in S:
        g = b""
        if x["fam"] in ("iadd", "isub", "fma"):
            v = ADD if x["fam"] != "fma" else L.dis.H("404c921020009001980a2c84")
            fl = ((L.DST, x["m"]), (L.SRC_A, x["srcs"][0]), (L.SRC_B, x["srcs"][1])) + (((70, 71, 72), x["srcs"][2]),) if x["fam"] == "fma" else ((L.DST, x["m"]), (L.SRC_A, x["srcs"][0]), (L.SRC_B, x["srcs"][1]))
            for bits, val in fl: v = L.put(v, bits, val)
            g = v.to_bytes(12 if x["fam"] == "fma" else 8, "little")
        if x["fam"] in ("base", "iadd", "isub", "fma"): f.write(f"{x['name']} {(LD + g + ST + END).hex()}\n")
    f.close(); main(f.name, spec)

if __name__ == "__main__":
    if sys.argv[1:2] == ["--memisa"]: memisa()
    elif sys.argv[1:2] == ["--synthetic"]: synthetic(sys.argv[2])
    else: main(sys.argv[1], sys.argv[2])
