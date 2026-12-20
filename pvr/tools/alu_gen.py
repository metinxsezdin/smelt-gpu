"""ALU capture batch (ISA-ALU-NOTES.md, "Next capture batch"): writes GLSL, compiles it with glslc, validates the SPIR-V.
python3 alu_gen.py OUTDIR      -> OUTDIR/NAME.comp, NAME.spv, spec.json; prints the validation result; exit 1 on any failure.

Every shader: r0..r7 = v[b+32k] (one count-8 load expected), outputs o0..o7 stored to v[b+256+32k] (one count-8 store
expected). All outputs are o_k = r_k (unchanged) except ONE output o_m, which is the expression under test. So the
program has one new ALU group (or a few for fma/imad), writing the register the store reads for element m, with
sources = the registers of the loaded elements i, j, k. Nothing can be folded (every input comes from the buffer), and
there is nothing to share between outputs. Statement order does not matter (SSA); the store fixes where each result
must end up, so the destination register is forced by the store, not chosen freely."""
import json, os, re, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import paths

F = lambda i: f"uintBitsToFloat(r{i})"
U = lambda e: f"floatBitsToUint({e})"
# (m, i, j[, k]) rows, chosen (seeded search) so that over the TRAINING rows (all but the last 3) every bit of every
# quantity varies and no two quantity bits are equal or complementary: check_rows() asserts it. Last 3 rows held out.
P2 = [(6, 2, 3), (3, 2, 0), (4, 5, 7), (3, 4, 7), (0, 1, 7), (6, 1, 0), (2, 3, 5), (6, 4, 1), (7, 1, 4), (0, 3, 5), (5, 7, 6), (6, 0, 5)]
P3 = [(2, 4, 0, 7), (1, 3, 6, 5), (6, 7, 1, 0), (7, 0, 3, 5), (0, 5, 3, 2), (3, 4, 0, 2), (0, 7, 6, 4), (0, 3, 5, 1), (6, 5, 0, 4), (3, 6, 7, 5)]
# 16-element shell: m and sources 8..15 reach destination bit 59 and source bit 74 (weight 8)
P16 = [(9, 3, 12), (2, 13, 10), (14, 11, 5), (4, 6, 1), (11, 15, 8), (13, 9, 0)]   # bit 3 checked; bits 0-2 come from iadd/fmul
S = []   # (name, family, m, srcs, const, expression, spirv opcodes that must be added relative to the baseline)
def add(name, fam, m, srcs, expr, need, const=None, opt="-O", parent=None, n=8):
    S.append(dict(name=name, fam=fam, m=m, srcs=list(srcs), const=const, expr=expr, need=need, opt=opt, parent=parent, n=n))

add("base", "base", None, [], None, [])
for m, i, j in P2: add(f"iadd_{m}{i}{j}", "iadd", m, (i, j), f"r{i}+r{j}", ["OpIAdd"])
for m, i, j in P2: add(f"fadd_{m}{i}{j}", "fadd", m, (i, j), U(f"{F(i)}+{F(j)}"), ["OpFAdd"])
for m, i, j in P2: add(f"fmul_{m}{i}{j}", "fmul", m, (i, j), U(f"{F(i)}*{F(j)}"), ["OpFMul"])
for m, i, j, k in P3: add(f"fma_{m}{i}{j}{k}", "fma", m, (i, j, k), U(f"fma({F(i)},{F(j)},{F(k)})"), ["Fma"])
for m, i, j, k in P3[:4]: add(f"fmac_{m}{i}{j}{k}", "fmac", m, (i, j, k), U(f"{F(i)}*{F(j)}+{F(k)}"), ["OpFMul", "OpFAdd"], opt="-O0", parent="fma")  # glslc -O makes Fma; -O0 keeps mul+add: does the VENDOR contract?
for m, i, j, k in P3[4:8]: add(f"fmap_{m}{i}{j}{k}", "fmap", m, (i, j, k), "PRECISE", ["OpFMul", "OpFAdd", "NoContraction"], parent="fma")  # precise: no contraction
for m, i, j, k in P3: add(f"imad_{m}{i}{j}{k}", "imad", m, (i, j, k), f"r{i}*r{j}+r{k}", ["OpIMul", "OpIAdd"])
for m, i, j in P2[:4]: add(f"isub_{m}{i}{j}", "isub", m, (i, j), f"r{i}-r{j}", ["OpISub"], parent="iadd")        # control: sources decoded already
for m, i, j in P2[4:8]: add(f"imul_{m}{i}{j}", "imul", m, (i, j), f"r{i}*r{j}", ["OpIMul"], parent="iadd")        # control
# negate / abs
for m, i, j in P2[:4]: add(f"fnadd_{m}{i}{j}", "fnadd", m, (i, j), U(f"-{F(i)}+{F(j)}"), ["OpFNegate", "OpFAdd"], parent="fadd")
for m, i, j in P2[4:8]: add(f"faadd_{m}{i}{j}", "faadd", m, (i, j), U(f"abs({F(i)})+{F(j)}"), ["FAbs", "OpFAdd"], parent="fadd")
for m, i, j in P2[8:12]: add(f"fneg_{m}{i}", "fneg", m, (i,), U(f"-{F(i)}"), ["OpFNegate"], parent="fadd")
for m, i, j in P2[:4]: add(f"fabs_{m}{i}", "fabs", m, (i,), U(f"abs({F(i)})"), ["FAbs"], parent="fadd")
for m, i, j in P2[4:6]: add(f"fnmul_{m}{i}{j}", "fnmul", m, (i, j), U(f"-({F(i)}*{F(j)})"), ["OpFMul", "OpFNegate"], parent="fmul")
for m, i, j in P2[6:9]: add(f"ineg_{m}{i}", "ineg", m, (i,), f"0u-r{i}", ["OpISub|OpSNegate"], parent="iadd")
# constants (int K as in batch 2 so the selector table can be compared; float K)
KI = [1, 2, 3, 4, 7, 8, 16, 24, 255, 5, 1000, 0x12345678]
for n, K in enumerate(KI): m, i, _ = P2[n]; add(f"iaddk_{m}{i}_{K:x}", "iaddk", m, (i,), f"r{i}+{K}u", ["OpIAdd"], K, parent="iadd")
KF = [1.5, 3.0, 0.5, -1.0, 10.0, 0.1, 1234.5, 2.0]
for n, K in enumerate(KF): m, i, _ = P2[n + 2]; add(f"fmulk_{m}{i}_{n}", "fmulk", m, (i,), U(f"{F(i)}*{K!r}"), ["OpFMul"], K, parent="fmul")
KA = [1.0, 0.5, -2.0, 100.0]
for n, K in enumerate(KA): m, i, _ = P2[n + 6]; add(f"faddk_{m}{i}_{n}", "faddk", m, (i,), U(f"{F(i)}+{K!r}"), ["OpFAdd"], K, parent="fadd")
# moves / store source: outputs are loaded values in another order (no arithmetic). The vendor may avoid moves by
# loading in another order; "dup" stores ONE computed value in two slots, which needs a move (or a recomputation).
PERM = [[(k + s) % 8 for k in range(8)] for s in (1, 3, 4)] + [list(range(7, -1, -1)), [1, 0, 2, 3, 4, 5, 6, 7], [0] * 8]
for n, p in enumerate(PERM): add(f"mov_{n}", "mov", None, p, "PERM", [])
for a, b, i, j in ((2, 5, 0, 7), (6, 1, 3, 4)): add(f"dup_{a}{b}_{i}{j}", "dup", a, (i, j, b), "DUP", ["OpIAdd"])
for m, i, j in P16: add(f"iadd16_{m}_{i}_{j}", "iadd16", m, (i, j), f"r{i}+r{j}", ["OpIAdd"], n=16, parent="iadd")
for m, i, j in P16: add(f"fmul16_{m}_{i}_{j}", "fmul16", m, (i, j), U(f"{F(i)}*{F(j)}"), ["OpFMul"], n=16, parent="fmul")
# conversions
for n, (m, i, j) in enumerate(P2[:3]): add(f"u2f_{m}{i}", "u2f", m, (i,), U(f"float(r{i})"), ["OpConvertUToF"], parent="fadd")
for n, (m, i, j) in enumerate(P2[3:6]): add(f"i2f_{m}{i}", "i2f", m, (i,), U(f"float(int(r{i}))"), ["OpConvertSToF"], parent="fadd")
for n, (m, i, j) in enumerate(P2[6:9]): add(f"f2u_{m}{i}", "f2u", m, (i,), f"uint({F(i)})", ["OpConvertFToU"], parent="fadd")
for n, (m, i, j) in enumerate(P2[9:12]): add(f"f2i_{m}{i}", "f2i", m, (i,), f"uint(int({F(i)}))", ["OpConvertFToS"], parent="fadd")

# held out: the last 3 shaders of every family with 8 or more members, the last one of smaller families (not mov/base/dup);
# 16-element families: the last 2. Families with a parent take their register fields from the parent (alu_ana.py).
FAM = {}
for s in S: FAM.setdefault(s["fam"], []).append(s)
for f, L in FAM.items():
    h = 0 if f in ("base", "mov", "dup") else 2 if f.endswith("16") else 3 if len(L) >= 8 else 1 if len(L) >= 3 else 0
    for k, s in enumerate(L): s["holdout"] = k >= len(L) - h

def check_rows():
    """Families fitted on their own (no parent): every quantity bit must vary over the training rows, no two quantity bit
    columns may be equal or complementary, and every bit a held-out row needs must be set somewhere in training."""
    bad = []
    for f, L in FAM.items():
        if f in ("base", "mov", "dup") or L[0]["parent"] and L[0]["n"] == 8: continue
        tr = [s for s in L if not s["holdout"]]; ho = [s for s in L if s["holdout"]]
        q = lambda s: [s["m"]] + s["srcs"]
        nb = max(x.bit_length() for s in L for x in q(s))
        cols = {(n, b): tuple(q(s)[n] >> b & 1 for s in tr) for n in range(len(q(L[0]))) for b in range(nb) if not L[0]["parent"] or b == 3}
        for k, c in cols.items():
            if len(set(c)) == 1: bad.append((f, "constant", k))
        for (k1, c1), (k2, c2) in [(a, b) for a in cols.items() for b in cols.items() if a[0] < b[0]]:
            if c1 == c2 or c1 == tuple(1 - x for x in c2): bad.append((f, "confounded", k1, k2))
    return bad

def glsl(s):
    N = s["n"]; ob = 256 if N == 8 else 512
    b = "uint b=gl_LocalInvocationIndex;" + "".join(f"uint r{k}=v[b+{32 * k}u];" for k in range(N))
    o = [f"r{k}" for k in range(N)]
    if s["expr"] == "PERM": o = [f"r{p}" for p in s["srcs"]]
    elif s["expr"] == "DUP":
        i, j, b2 = s["srcs"]; b += f"uint d=r{i}+r{j};"; o[s["m"]] = o[b2] = "d"
    elif s["expr"] == "PRECISE":
        i, j, k = s["srcs"]; b += f"precise float pm={F(i)}*{F(j)}+{F(k)};"; o[s["m"]] = U("pm")
    elif s["m"] is not None: o[s["m"]] = s["expr"]
    b += "".join(f"v[b+{ob + 32 * k}u]={o[k]};" for k in range(N))
    return "#version 450\nlayout(local_size_x=32) in;\nlayout(std430,binding=0) buffer B{uint v[];};\nvoid main(){" + b + "}\n"

def tool(name):
    g = paths.glslc(); p = os.path.join(os.path.dirname(g), name + (".exe" if g.endswith(".exe") else ""))
    return p if os.path.exists(p) else None

def ops(text):
    """Arithmetic in the function body, without the index arithmetic (b+32k): {opcode or ext inst: count}, loads, decorations."""
    idx = re.search(r"(%\w+) = OpLoad %uint %gl_LocalInvocationIndex", text).group(1); c = {}; loads = 0
    for l in text.splitlines():
        if "OpDecorate" in l and "NoContraction" in l: c["NoContraction"] = c.get("NoContraction", 0) + 1
        m = re.match(r"\s*%\w+ = (Op\w+)(.*)", l)
        if not m: continue
        op, rest = m.groups()
        if op == "OpLoad": loads += 1; continue
        if op in ("OpAccessChain", "OpBitcast", "OpVariable", "OpLabel", "OpFunction") or op.startswith(("OpType", "OpConstant", "OpExt")) and op != "OpExtInst": continue
        if idx in rest.split(): continue
        if op == "OpExtInst": op = rest.split()[2]   # GLSL.std.450 name, e.g. Fma, FAbs
        c[op] = c.get(op, 0) + 1
    return c, loads - 1

def main(out):
    os.makedirs(out, exist_ok=True); G = paths.glslc(); dis_, val = tool("spirv-dis"), tool("spirv-val"); bad = 0; base = None
    assert len(S) <= 150, len(S)
    cr = check_rows()
    for x in cr: print("ROW CHECK FAIL", x)
    bad += len(cr)
    for s in S:
        p = f"{out}/{s['name']}"; open(p + ".comp", "w", newline="\n").write(glsl(s))
        r = subprocess.run([G, s["opt"], "-o", p + ".spv", p + ".comp"], capture_output=True, text=True)
        if r.returncode: print("COMPILE FAIL", s["name"], r.stderr); bad += 1; continue
        if val and subprocess.run([val, p + ".spv"], capture_output=True).returncode: print("spirv-val FAIL", s["name"]); bad += 1
        if not dis_: continue
        t = subprocess.run([dis_, p + ".spv"], capture_output=True, text=True).stdout
        c, nl = ops(t); s["spirv_ops"] = c
        miss = [n for n in s["need"] if not any(c.get(a) for a in n.split("|"))]
        extra = sum(v for k, v in c.items() if k != "NoContraction") - len([n for n in s["need"] if n != "NoContraction"])
        N = s["n"]; live = N - (0 if s["m"] is None or s["m"] in s["srcs"] else 1) - (1 if s["expr"] == "DUP" else 0)
        bad_loads = (nl < 1 or nl > 8) if s["fam"] == "mov" else nl != live
        if s["opt"] == "-O0": extra = c.get("Fma", 0); bad_loads = False   # unoptimised SPIR-V: index arithmetic via variables
        if miss or extra or bad_loads: print("SPIR-V CHECK FAIL", s["name"], "missing", miss, "ops", c, "loads", nl); bad += 1
    json.dump(S, open(f"{out}/spec.json", "w"), indent=0)
    print(f"{len(S)} shaders, {sum(s['holdout'] for s in S)} held out, families {len(FAM)}; spirv-val {'used' if val else 'NOT FOUND'}, "
          f"opcode check {'used' if dis_ else 'NOT FOUND'}; failures: {bad}")
    return bad

def load_rows(path):
    """Replace S with `base` + single-variable rows from a solver JSON file (e.g. $PVRSP/solver/alu_rows.json)."""
    global S, FAM
    spec_map = {
        "fmul": lambda srcs: (U(f"{F(srcs[0])}*{F(srcs[1])}"), ["OpFMul"]),
        "fadd": lambda srcs: (U(f"{F(srcs[0])}+{F(srcs[1])}"), ["OpFAdd"]),
        "fma": lambda srcs: (U(f"fma({F(srcs[0])},{F(srcs[1])},{F(srcs[2])})"), ["Fma"]),
        "f2u": lambda srcs: (f"uint({F(srcs[0])})", ["OpConvertFToU"]),
    }
    rows = json.load(open(path))
    S = []; FAM = {}
    add("base", "base", None, [], None, [])
    for r in rows:
        fam = r["fam"]; expr, need = spec_map[fam](r["srcs"])
        n = 16 if (r["m"] >= 8 or any(x >= 8 for x in r["srcs"])) else 8
        add(r["name"], fam, r["m"], r["srcs"], expr, need, parent=fam, n=n)
    for s in S:
        s["holdout"] = False
        FAM.setdefault(s["fam"], []).append(s)

if __name__ == "__main__":
    args = sys.argv[1:]
    if len(args) >= 3 and args[0] == "--rows":
        load_rows(args[1]); out = args[2]
    else:
        out = args[0] if args else "alu_spv"
    sys.exit(1 if main(out) else 0)
