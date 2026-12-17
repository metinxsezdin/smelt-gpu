"""ALU destination and store data register from the captures we already have (batch 3, memisa). See ISA-ALU-NOTES.md.
Held-out sets are fixed below BEFORE fitting; the fit never looks at them. Counts are of distinct groups / distinct
(group, store) pairs, never of program copies.  python3 alu_old.py"""
import gzip, os, sys
import alu_lib as L

# ------------------------------------------------------------------ held-out lists (written before any fit)
PROD_TRAIN, PROD_HOLD, PROD_EXTRA = (1, 2, 3, 4), (5, 6), (7,)     # batch 3 products r_k * K_k; k = 7 is extrapolation only
STORE_TRAIN = {"nld_2", "nld_3", "op_add"}                          # store data field found from these three
VS_TRAIN = {"nld_2", "nld_3", "nld_4", "nld_7", "nld_8"}            # store S field vs start-group V found from these
ADDR_TRAIN = {"nst_3", "nst_5", "nst_6", "nst_7"}                   # address group DST = F of the memory groups, seen here

def batch3():
    return {l.split()[0]: bytes.fromhex(l.split()[1]).rstrip(b"\0") for l in gzip.open(L.dis.__file__.replace("tools/dis.py", "isa_codes3.txt.gz"), "rt")}
def memisa():
    d = L.scratch("memisa"); return {l.split()[0]: bytes.fromhex(l.split()[1]) for l in open(d + "/codes.txt")}

def products(B):
    g = [L.gint(x) for x in L.groups(B["and_0_1"]) if len(x) == 3 and x[0] & 0xff in (0x20, 0x60)]
    assert len(g) == 8; return g
def test_products(B):
    """Fields of the 12-byte mul with a constant: dst = k+1, first source = k+1 (in place), second source = constant slot k+5.
    The batch 3 register muls (dst = t = 0, sources = register numbers) are added to separate dst from the first source."""
    P = products(B); S = []
    for k in PROD_TRAIN: S.append((P[k], {"dst": k + 1, "a": k + 1, "b": k + 5, "konst": 1}))
    for n, c in B.items():
        op, i, j = n.split("_")
        if op != "mul": continue
        x = [L.gint(g) for g in L.groups(c) if len(g) == 3 and L.dis.decode(g)[0].startswith("mul")]
        lo, hi = sorted((int(i), int(j)))
        S.append((x[0], {"dst": 0, "a": lo + 1, "b": hi + 1, "konst": 0}))
    F, const, unexpl = L.find_fields(S, 96, ["dst", "a", "b", "konst"])
    print("products: fields found from k=%s + %d register muls:" % (PROD_TRAIN, len(S) - len(PROD_TRAIN)))
    for n, b in F.items(): print(f"   {n:5} {b}")
    print("   not explained:", unexpl)
    ok = 0
    for k in PROD_HOLD + PROD_EXTRA:
        want = {"dst": k + 1, "a": k + 1, "b": k + 5}
        v = P[PROD_TRAIN[-1]]
        for n, bits in F.items():
            if n == "konst": continue
            for s in range(max(want[n].bit_length(), len(bits))):
                if s >= len(bits) or bits[s] is None or len(bits[s]) != 1:
                    if want[n] >> s & 1: v = None; break
                    continue
                v = L.put(v, bits[s], want[n] >> s & 1)
            if v is None: break
        r = v == P[k]; tag = "held-out" if k in PROD_HOLD else "extrapolation"
        ok += r and k in PROD_HOLD
        print(f"   k={k} ({tag}): {'RIGHT' if r else 'WRONG'}" + ("" if r or v is None else f" bits {[b for b in range(96) if (v ^ P[k]) >> b & 1]}") + (" (needs a bit never seen)" if v is None else ""))
    print(f"products held-out: {ok} of {len(PROD_HOLD)}")
    return ok, len(PROD_HOLD)

def alu4c(g):
    """8- or 12-byte integer group of the 'c'-family (byte 1 = 4c/4e/cc) that has the DST field. None for others."""
    return len(g) in (2, 3) and (g[0] >> 8 & 0xff) in (0x4c, 0x4e, 0xcc, 0x8c, 0x2c) and not L.is_mem(g)

def store_truth(name, g):
    """What the first stored element is, from the GLSL alone: ('alu', k) = written by the last integer ALU group minus k,
    ('ld', None) = the loaded register, None = cannot say (float/logic groups, several loads, address-only groups)."""
    base = name.split("_")[0]
    if name in ("nld_1", "nst_1", "sts_1"): return ("ld", None)       # one load, stored unchanged (x+0)
    if base in ("nld", "str", "srm") or name in ("op_add", "op_sub", "op2_add", "op2_sub", "bind3"): return ("alu", 0)
    if base in ("nst",): return ("alu", int(name.split("_")[1]) - 1)       # x+0 .. x+n-1, last one computed last
    if base in ("ldo", "sto", "src", "wg", "idx", "bind", "vec2", "vec4") or name in ("nld_1", "barrier", "nobarrier"): return ("ld", None)
    return None

def test_store(M):
    rows = {}
    for n, c in M.items():
        g = L.groups(c); mem = [x for x in g if L.is_mem(x)]
        if len(mem) < 2: continue
        t = store_truth(n, g)
        if t is None: continue
        st = L.gint(mem[-1]); have = L.get(st, L.ST_DATA)
        if t[0] == "alu":
            a = [x for x in g[:g.index(mem[-1])] if alu4c(x)]
            if not a: continue
            if n.startswith("nst") or n.startswith("sts"):
                pass
            want = L.get(L.gint(a[-1]), L.DST) - t[1]; key = (L.hexg(a[-1]), L.hexg(mem[-1]))
            # only rows whose last ALU group writes a plain register (no D write: byte 1 != 4e)
            if a[-1][0] >> 8 & 0xff == 0x4e: continue
        else:
            ld = [x for x in mem[:-1]]
            if len(ld) != 1: continue
            want = L.get(L.gint(ld[0]), L.LD_C); key = (L.hexg(ld[0]), L.hexg(mem[-1]))
        rows.setdefault(key, []).append((n, want, have))
    tr = [k for k, v in rows.items() if any(n in STORE_TRAIN for n, _, _ in v)]
    ok = tot = 0; bad = []
    for k, v in rows.items():
        if k in tr: continue
        n, want, have = v[0]; tot += 1
        if (want & 3) == have and want < 4: ok += 1
        elif want >= 4 and (want & 3) == have: ok += 1                    # only the low 2 bits are known
        else: bad.append((n, want, have))
    print(f"store data field (bits 25,26) = destination of the producing ALU group / load register C: held-out {ok} of {tot} distinct (group, store) pairs")
    print("   (programs per pair: " + ", ".join(f"{v[0][0]}" + (f"+{len(v) - 1}" if len(v) > 1 else "") for k, v in rows.items() if k not in tr) + ")")
    for b in bad: print("   WRONG", b)
    return ok, tot

def test_vs(M, B):
    rows = {}
    for n, c in list(M.items()) + [("batch3", B["and_0_1"])]:
        g = L.groups(c); mem = [x for x in g if L.is_mem(x)]
        if len(g[0]) != 2 or L.is_mem(g[0]) or not mem: continue
        if (g[0][0] & 0xff) not in (0x4b, 0x5b, 0x7b): continue
        st = L.gint(mem[-1])
        if not st >> 53 & 1: continue                                   # bit 53 clear: S not used (nst/sts stores have S = 0)
        rows.setdefault((L.hexg(g[0]), L.hexg(mem[-1])), []).append((n, L.get(L.gint(g[0]), L.START_V), L.get(st, L.ST_S), st >> 53 & 1))
    ok = tot = 0
    for k, v in rows.items():
        if any(n in VS_TRAIN for n, *_ in v): continue
        n, V, S, b53 = v[0]; tot += 1; ok += V == S and b53 == 1
        if V != S: print("   WRONG", n, V, S)
    print(f"store bits 52,54,55,56 = start-group bits 4,24,33,42 (and bit 53 set): POST-HOC fit (not held out), {ok} of {tot} further distinct pairs ({', '.join(v[0][0] for k, v in rows.items() if not any(n in VS_TRAIN for n, *_ in v))})")
    return ok, tot

def test_addr(M):
    """The address group (the 12-byte ALU group right before the first load: c04c8e38/d04c8638 ...) writes DST = F of the
    loads and stores. Only programs whose memory groups all have the same F and that have such a group."""
    rows = {}
    for n, c in M.items():
        g = L.groups(c); mem = [i for i, x in enumerate(g) if L.is_mem(x)]
        if not mem or mem[0] == 0: continue
        a = g[mem[0] - 1]
        if len(a) != 3 or not alu4c(a): continue
        Fs = {L.get(L.gint(g[i]), L.ADDR_F) for i in mem}
        if len(Fs) != 1: continue
        rows.setdefault((L.hexg(a), tuple(L.hexg(g[i]) for i in mem)), []).append((n, L.get(L.gint(a), L.DST), Fs.pop()))
    ok = tot = 0; bad = []
    for k, v in rows.items():
        if any(n in ADDR_TRAIN for n, *_ in v): continue
        n, d, f = v[0]; tot += 1; ok += d == f
        if d != f: bad.append(v[0])
    print(f"address group DST = F (bits 42,43,44,45,50) of the memory groups: held-out {ok} of {tot} distinct pairs; wrong: {bad}")
    return ok, tot

if __name__ == "__main__":
    B = batch3(); M = memisa()
    r = [test_products(B), test_store(M), test_vs(M, B), test_addr(M)]
    pass  # one line per field above; the address test is a failed hypothesis, not added up
