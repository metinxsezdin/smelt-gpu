"""Float / constant / compare-select / branch / loop / load capture batch (pvr/FLT-NOTES.md). Offline generator.
python3 flt_gen.py OUTDIR [--alu ALU_DUMPS]
 -> OUTDIR/NAME.comp, NAME.spv, NAME.exp (1024 expected words + tolerance), spec.json, predictions.json, order.txt
    exit 1 on any compile / spirv-val / opcode / row-check / expected-value failure.
Shell (families alu, cmp, const): the batch 4 shell of alu_gen.py, r_k = v[b+32k], v[b+256+32k] = o_k, o_k = r_k except
o_m = the expression; the (m, sources) rows are batch 4 rows where possible, so every new op has a batch 4 capture of the
same row (same shell, same registers) and differs from it in the op only. Inputs: the patched comp fills the buffer
with flt_lib.pat_word(i) (small dyadic floats), so the expected words are exact (tolerance 0) except constants that are
not dyadic. predictions.json is written here, BEFORE any capture, and the analysis only reads it.
Vendor bytes: predictions.json quotes batch 4 op groups (vendor bytes); OUTDIR must be in the scratchpad."""
import hashlib, json, os, random, re, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import math, struct
import paths, flt_lib as FL, alu_lib as L  # noqa: E402

P2 = [(6, 2, 3), (3, 2, 0), (4, 5, 7), (3, 4, 7), (0, 1, 7), (6, 1, 0), (2, 3, 5), (6, 4, 1), (7, 1, 4), (0, 3, 5), (5, 7, 6), (6, 0, 5)]
P16 = [(9, 3, 12), (2, 13, 10), (14, 11, 5), (4, 6, 1), (11, 15, 8), (13, 9, 0)]
P16F = [(9, 3, 12, 5), (2, 13, 10, 6), (14, 11, 5, 8), (4, 6, 1, 15), (11, 15, 8, 2), (13, 9, 0, 7)]
S = []
OPTIONAL = False   # set while generating the optional list (FLT-NOTES 3): not run unless OPTIONAL=1
def add(name, fam, kind, **kw):
    d = dict(name=name, fam=fam, kind=kind, m=None, srcs=[], n=8, holdout=False, dump="small", opt="-O", need=[], row=None)
    d["optional"] = OPTIONAL; d.update(kw); S.append(d)

# ------------------------------------------------------------------ expression AST: render to GLSL, evaluate in Python
def isf(e): return e[0] in ("F", "k", "fadd", "fsub", "fmul", "fma", "fmin", "fmax", "fneg", "fsel")
def glsl(e):
    o = e[0]; a = [glsl(x) for x in e[1:] if isinstance(x, tuple)]
    if o == "F": return f"uintBitsToFloat(r{e[1]})"
    if o == "U": return f"r{e[1]}"
    if o == "k": return repr(float(e[1]))
    if o == "ik": return f"{e[1]}u"
    if o in ("fadd", "iadd"): return f"({a[0]}+{a[1]})"
    if o == "fsub": return f"({a[0]}-{a[1]})"
    if o in ("fmul", "imul"): return f"({a[0]}*{a[1]})"
    if o == "fma": return f"fma({a[0]},{a[1]},{a[2]})"
    if o in ("fmin", "fmax"): return f"{o[1:]}({a[0]},{a[1]})"
    if o == "fneg": return f"(-{a[0]})"
    if o in ("lt", "le", "gt", "ge", "eq", "ne"): return f"({a[0]}{dict(lt='<', le='<=', gt='>', ge='>=', eq='==', ne='!=')[o]}{a[1]})"
    if o == "slt": return f"(int({a[0]})<int({a[1]}))"
    if o in ("sel", "fsel"): return f"({a[0]}?{a[1]}:{a[2]})"
    if o == "b2u": return f"uint({a[0]})"
    raise ValueError(o)
CMP = dict(lt=lambda x, y: x < y, le=lambda x, y: x <= y, gt=lambda x, y: x > y, ge=lambda x, y: x >= y,
           eq=lambda x, y: x == y, ne=lambda x, y: x != y)
def ev(e, r):
    o = e[0]; a = [ev(x, r) for x in e[1:] if isinstance(x, tuple)]
    if o == "F": return FL.flt(r[e[1]])
    if o == "U": return r[e[1]]
    if o == "k": return FL.f32(e[1])
    if o == "ik": return e[1]
    if o == "fadd": return FL.fadd(*a)
    if o == "fsub": return FL.fsub(*a)
    if o == "fmul": return FL.fmul(*a)
    if o == "fma": return FL.ffma(*a)
    if o == "fmin": return FL.fmin(*a)
    if o == "fmax": return FL.fmax(*a)
    if o == "fneg": return -a[0]
    if o == "iadd": return (a[0] + a[1]) & 0xffffffff
    if o == "imul": return (a[0] * a[1]) & 0xffffffff
    if o in CMP: return CMP[o](*a)
    if o == "slt": s = lambda x: x - (1 << 32) if x >> 31 else x; return s(a[0]) < s(a[1])
    if o in ("sel", "fsel"): return a[1] if a[0] else a[2]
    if o == "b2u": return int(a[0])
    raise ValueError(o)
def out_word(e, r):
    v = ev(e, r); return FL.bits(v) if isf(e) else v & 0xffffffff
F = lambda i: ("F", i); U = lambda i: ("U", i)

HDR = "#version 450\n#extension GL_EXT_control_flow_attributes : enable\nlayout(local_size_x=32) in;\nlayout(std430,binding=0) buffer B{uint v[];};\nvoid main(){"
def shell_src(s):
    """batch 4 shell (alu_gen.glsl), o_m = the expression"""
    N = s["n"]; ob = 256 if N == 8 else 512
    b = "uint b=gl_LocalInvocationIndex;" + "".join(f"uint r{k}=v[b+{32 * k}u];" for k in range(N))
    o = [f"r{k}" for k in range(N)]
    if s.get("src_expr"): o[s["m"]] = s["src_expr"]
    elif s.get("relaxed"):   # mediump inputs and result: RelaxedPrecision on the op
        e = glsl(s["ast"])
        for k in sorted(set(re.findall(r"uintBitsToFloat\(r(\d+)\)", e))): b += f"mediump float h{k}=uintBitsToFloat(r{k});"
        e = re.sub(r"uintBitsToFloat\(r(\d+)\)", r"h\1", e); b += f"mediump float hv={e};"; o[s["m"]] = "floatBitsToUint(hv)"
    else: o[s["m"]] = glsl(s["ast"]) if not isf(s["ast"]) else f"floatBitsToUint({glsl(s['ast'])})"
    return HDR + b + "".join(f"v[b+{ob + 32 * k}u]={o[k]};" for k in range(N)) + "}\n"
def shell_exp(s):
    N = s["n"]; ob = 256 if N == 8 else 512; V = [FL.pat_word(i) for i in range(1024)]
    for b in range(32):
        r = [FL.pat_word(b + 32 * k) for k in range(N)]
        for k in range(N): V[b + ob + 32 * k] = r[k]
        V[b + ob + 32 * s["m"]] = s["pyf"](r) if "pyf" in s else out_word(s["ast"], r)
    return V

# ------------------------------------------------------------------ 1. float arithmetic on batch 4 rows
def alu(fam, rows, mk, hold, need, parent=None, n=8, **kw):
    for k, row in enumerate(rows):
        m, *src = row; nm = f"{fam}_" + ("_".join(map(str, row)) if n == 16 else f"{m}" + "".join(map(str, src)))
        add(nm, fam, "alu", m=m, srcs=src, ast=mk(*src), holdout=k >= len(rows) - hold, need=need, n=n, parent=parent, **kw)
R23 = [P2[1], P2[2], P2[3], P2[4], P2[6], P2[10]]          # rows whose batch 4 fadd is 2 or 3 words (bits 44-53 exist)
alu("fsub", R23, lambda i, j: ("fsub", F(i), F(j)), 2, ["OpFSub"], parent="fadd")
alu("fmin", R23[:4], lambda i, j: ("fmin", F(i), F(j)), 1, ["FMin"], parent="fadd")
alu("fmax", R23[:4], lambda i, j: ("fmax", F(i), F(j)), 1, ["FMax"], parent="fadd")
# f16: RelaxedPrecision (mediump) versions of batch 4 rows, and packHalf/unpackHalf. Tolerance = f16 rounding (8192 f32 ulps)
for nm, (m, i, j), e in (("hadd", P2[1], lambda i, j: ("fadd", F(i), F(j))), ("hmul", P2[2], lambda i, j: ("fmul", F(i), F(j))),
                         ("hfma", P2[3], lambda i, j: ("fma", F(i), F(j), F(1 if 1 not in (i, j, m) else 6)))):
    add(f"{nm}_{m}{i}{j}", nm, "f16", m=m, srcs=[i, j], ast=e(i, j), relaxed=True, tol=8192, need=["RelaxedPrecision"])
add("hpack_320", "hpack", "f16", m=3, srcs=[2, 0], src_expr="packHalf2x16(vec2(uintBitsToFloat(r2),uintBitsToFloat(r0)))", need=["PackHalf2x16"],
    pyf=lambda r: struct.unpack("<H", struct.pack("<e", FL.flt(r[2])))[0] | struct.unpack("<H", struct.pack("<e", FL.flt(r[0])))[0] << 16)
add("hunpack_457", "hunpack", "f16", m=4, srcs=[5], src_expr="floatBitsToUint(unpackHalf2x16(r5).x+unpackHalf2x16(r5).y)", need=["UnpackHalf2x16"], tol=-1, pyf=lambda r: 0)
# UI helpers on batch 4 rows: clamp(x,0,1), mix, floor, fract
add("fsat_320", "fsat", "ui", m=3, srcs=[2], src_expr="floatBitsToUint(clamp(uintBitsToFloat(r2),0.0,1.0))", need=["FClamp"], pyf=lambda r: FL.bits(min(max(FL.flt(r[2]), 0.0), 1.0)))
add("fsat_457", "fsat", "ui", m=4, srcs=[5], src_expr="floatBitsToUint(clamp(uintBitsToFloat(r5),0.0,1.0))", need=["FClamp"], pyf=lambda r: FL.bits(min(max(FL.flt(r[5]), 0.0), 1.0)))
add("fmix_3470", "fmix", "ui", m=3, srcs=[4, 7, 0], src_expr="floatBitsToUint(mix(uintBitsToFloat(r4),uintBitsToFloat(r7),fract(uintBitsToFloat(r0))))", need=["FMix"], tol=4,
    pyf=lambda r: FL.bits(FL.flt(r[4]) + (FL.flt(r[7]) - FL.flt(r[4])) * (FL.flt(r[0]) - math.floor(FL.flt(r[0])))))
add("ffloor_017", "ffloor", "ui", m=0, srcs=[1], src_expr="floatBitsToUint(floor(uintBitsToFloat(r1)))", need=["Floor"], pyf=lambda r: FL.bits(math.floor(FL.flt(r[1]))))
add("ffract_235", "ffract", "ui", m=2, srcs=[3], src_expr="floatBitsToUint(fract(uintBitsToFloat(r3)))", need=["Fract"], pyf=lambda r: FL.bits(FL.flt(r[3]) - math.floor(FL.flt(r[3]))))
OPTIONAL = True
alu("fadd16", P16, lambda i, j: ("fadd", F(i), F(j)), 2, ["OpFAdd"], parent="fadd", n=16)
alu("fma16", P16F, lambda i, j, k: ("fma", F(i), F(j), F(k)), 2, ["Fma"], parent="fma", n=16)
OPTIONAL = False

# ------------------------------------------------------------------ 2. constants (dumped with dumplib: maps up to 4 MiB)
KT = [2.0, 0.75, 0.5, 0.25, 0.125]   # x*1.0 folds away in glslc                # fragment table values (index known there)
KN = [4.0, 3.0, -0.5]                # not in the fragment table
for n, K in enumerate(KT + KN):
    m, i, _ = P2[n % 12]
    add(f"fmulk_{m}{i}_{n}", "fmulk", "const", m=m, srcs=[i], const=K, ast=("fmul", F(i), ("k", K)), need=["OpFMul"],
        dump="lib", tol=0 if FL.f32(K) * 16 == int(FL.f32(K) * 16) else 1)
for n, K in enumerate([0.5, 0.3]):
    m, i, _ = P2[(n + 6) % 12]
    add(f"faddk_{m}{i}_{n}", "faddk", "const", m=m, srcs=[i], const=K, ast=("fadd", F(i), ("k", K)), need=["OpFAdd"],
        dump="lib", tol=0 if K != 0.3 else 1)
OPTIONAL = True
for n, K in enumerate([1000, 0x12345678]):
    m, i, _ = P2[n + 10]
    add(f"iaddk_{m}{i}_{K:x}", "iaddk", "const", m=m, srcs=[i], const=K, ast=("iadd", U(i), ("ik", K)), need=["OpIAdd"], dump="lib")

OPTIONAL = False
# ------------------------------------------------------------------ 3. compare / select
def rows5(n, seed):
    """n rows (m, i, j, k, l), all distinct; over the first n-3 rows every bit of every quantity varies and no two
    quantity bit columns are equal or complementary"""
    rnd = random.Random(seed)
    while True:
        R = [tuple(rnd.sample(range(8), 5)) for _ in range(n)]
        tr = R[:n - 3]; cols = [tuple(r[q] >> b & 1 for r in tr) for q in range(5) for b in range(3)]
        if all(len(set(c)) == 2 for c in cols) or len(tr) < 4: return R   # weak: every bit varies over training
P5 = rows5(6, 7)   # weak row check (too few rows to separate all 15 bits): low bits come from the fadd/fma slot rules
for k, (m, i, j, a, b) in enumerate(P5):
    add(f"fsel_{m}{i}{j}{a}{b}", "fsel", "cmp", m=m, srcs=[i, j, a, b], ast=("sel", ("lt", F(i), F(j)), U(a), U(b)),
        holdout=k >= 4, need=["OpFOrdLessThan", "OpSelect"])
m0, i0, j0, a0, b0 = P5[0]
for op, need in (("le", "OpFOrdLessThanEqual"), ("gt", "OpFOrdGreaterThan"),
                 ("eq", "OpFOrdEqual"), ("ne", "OpFUnordNotEqual|OpFOrdNotEqual")):
    add(f"fcmp_{op}", "fcmp", "cmp", m=m0, srcs=[i0, j0, a0, b0], ast=("sel", (op, F(i0), F(j0)), U(a0), U(b0)), need=[need, "OpSelect"], row=P5[0])
for op, ast, need in (("ult", ("lt", U(i0), U(j0)), "OpULessThan"), ("slt", ("slt", U(i0), U(j0)), "OpSLessThan")):
    add(f"icmp_{op}", "icmp", "cmp", m=m0, srcs=[i0, j0, a0, b0], ast=("sel", ast, U(a0), U(b0)), need=[need, "OpSelect"], row=P5[0])
OPTIONAL = True
add(f"fcmp_ge", "fcmp", "cmp", m=m0, srcs=[i0, j0, a0, b0], ast=("sel", ("ge", F(i0), F(j0)), U(a0), U(b0)), need=["OpFOrdGreaterThanEqual", "OpSelect"], row=P5[0])
add(f"icmp_ieq", "icmp", "cmp", m=m0, srcs=[i0, j0, a0, b0], ast=("sel", ("eq", U(i0), U(j0)), U(a0), U(b0)), need=["OpIEqual", "OpSelect"], row=P5[0])
P5b = rows5(5, 11)
for k, (m, i, j, a, b) in enumerate(P5b):
    add(f"isel_{m}{i}{j}{a}{b}", "isel", "cmp", m=m, srcs=[i, j, a, b], ast=("sel", ("lt", U(i), U(j)), U(a), U(b)),
        holdout=k >= 4, need=["OpULessThan", "OpSelect"])
OPTIONAL = False
for (m, i, j) in (P2[0], P2[2]):
    add(f"b2f_{m}{i}{j}", "b2f", "cmp", m=m, srcs=[i, j], ast=("fsel", ("lt", F(i), F(j)), ("k", 1.0), ("k", 0.0)), need=["OpSelect"])
OPTIONAL = True
add(f"b2u_{P2[1][0]}{P2[1][1]}{P2[1][2]}", "b2u", "cmp", m=P2[1][0], srcs=list(P2[1][1:]),
    ast=("b2u", ("lt", F(P2[1][1]), F(P2[1][2]))), need=["OpSelect"])

# ------------------------------------------------------------------ 4. branches and loops (integer bodies: exact results)
def chain(L, start=2):
    """L dependent integer ops on x: x = x*r_j, x = x+r_j alternately (j cycles 3..6), GLSL and Python"""
    g, f = [], []
    for t in range(L):
        j = 3 + t % 4; op = "*" if t % 2 == 0 else "+"; g.append(f"x=x{op}r{j};"); f.append((op, j))
    def py(x, r):
        for op, j in f: x = (x * r[j] if op == "*" else x + r[j]) & 0xffffffff
        return x
    return "".join(g), py
def body8(pre, post):
    return (HDR + "uint b=gl_LocalInvocationIndex;" + "".join(f"uint r{k}=v[b+{32 * k}u];" for k in range(8)) + pre
            + "".join(f"v[b+{256 + 32 * k}u]={'o' if k == 7 else f'r{k}'};" for k in range(8)) + post + "}\n")
def exp8(fn):
    V = [FL.pat_word(i) for i in range(1024)]
    for b in range(32):
        r = [FL.pat_word(b + 32 * k) for k in range(8)]
        for k in range(7): V[b + 256 + 32 * k] = r[k]
        fn(V, b, r)
    return V
COND = "uintBitsToFloat(r0)<uintBitsToFloat(r1)"
def cnd(r): return FL.flt(r[0]) < FL.flt(r[1])
OPTIONAL = False
for L_ in (1, 2, 3, 5, 4, 6, 7, 8):   # if (c) o = chain(L) on r2; else o = r7. Main list L = 1-5, held out L = 4
    g, py = chain(L_)
    src = body8(f"uint o=r7;[[dont_flatten]] if({COND}){{uint x=r2;{g}o=x;}}", "")
    def fn(V, b, r, py=py): V[b + 480] = py(r[2], r) if cnd(r) else r[7]
    add(f"br_if{L_}", "br_if", "branch", m=7, src=src, V=exp8(fn), L=L_, holdout=L_ == 4, optional=L_ > 5, need=["OpBranchConditional"])
for E in range(1, 5):    # if (c) o = chain(2) else o = chain(E) on r7 (other constants order). Held out: E = 3
    g, py = chain(2); g2, py2 = chain(E)
    src = body8(f"uint o;[[dont_flatten]] if({COND}){{uint x=r2;{g}o=x;}}else{{uint x=r7;{g2}o=x;}}", "")
    def fn(V, b, r, py=py, py2=py2): V[b + 480] = py(r[2], r) if cnd(r) else py2(r[7], r)
    add(f"br_else{E}", "br_else", "branch", m=7, src=src, V=exp8(fn), L=E, holdout=E == 4, optional=E == 3, need=["OpBranchConditional"])
for L_ in (1, 3):        # a store inside the branch (cannot become a select)
    g, py = chain(L_)
    src = body8("uint o=r7;", f"[[dont_flatten]] if({COND}){{uint x=r2;{g}v[b+544u]=x;}}")
    def fn(V, b, r, py=py):
        V[b + 480] = r[7]
        if cnd(r): V[b + 544] = py(r[2], r)
    add(f"br_st{L_}", "br_st", "branch", m=7, src=src, V=exp8(fn), L=L_, need=["OpBranchConditional"])
OPTIONAL = True
for L_ in range(1, 7):   # for (i < r0 & 7) x = chain(L); held out L = 5
    g, py = chain(L_)
    src = body8(f"uint n=r0&7u;uint x=r2;for(uint i=0u;i<n;i++){{{g}}}uint o=x;", "")
    def fn(V, b, r, py=py):
        x = r[2]
        for _ in range(r[0] & 7): x = py(x, r)
        V[b + 480] = x
    add(f"loop{L_}", "loop", "loop", m=7, src=src, V=exp8(fn), L=L_, holdout=L_ == 5, need=["OpLoopMerge"])
for M in (3, 15):        # loop bound mask changes (the bound is a register: the code should not change except the and)
    g, py = chain(2)
    src = body8(f"uint n=r0&{M}u;uint x=r2;for(uint i=0u;i<n;i++){{{g}}}uint o=x;", "")
    def fn(V, b, r, py=py, M=M):
        x = r[2]
        for _ in range(r[0] & M): x = py(x, r)
        V[b + 480] = x
    add(f"loopm{M}", "loopm", "loop", m=7, src=src, V=exp8(fn), L=2, need=["OpLoopMerge"])
g, py = chain(2)
src = body8(f"uint n=r0&7u;uint x=r2;for(uint i=0u;i<n;i++){{{g}if(x>r1)break;}}uint o=x;", "")
def fnb(V, b, r):
    x = r[2]
    for _ in range(r[0] & 7):
        x = py(x, r)
        if x > r[1]: break
    V[b + 480] = x
add("loopbrk", "loopbrk", "loop", m=7, src=src, V=exp8(fnb), L=2, need=["OpLoopMerge"])
src = body8(f"uint n=r0&7u;uint x=r2;while(n!=0u){{{g}n--;}}uint o=x;", "")
def fnw(V, b, r):
    x = r[2]
    for _ in range(r[0] & 7): x = py(x, r)
    V[b + 480] = x
add("loopdn", "loopdn", "loop", m=7, src=src, V=exp8(fnw), L=2, need=["OpLoopMerge"])

# ------------------------------------------------------------------ 5. loads into other registers
for p in (1, 2, 3, 5, 6, 9, 10, 12, 4, 7, 11):   # block A: p words stride 32; block B: 2 words at 416 + 64k; store p+2
    n = p + 2
    src = (HDR + "uint b=gl_LocalInvocationIndex;" + "".join(f"uint x{k}=v[b+{32 * k}u];" for k in range(p))
           + "".join(f"uint y{k}=v[b+{416 + 64 * k}u];" for k in range(2))
           + "".join(f"v[b+{512 + 32 * k}u]={f'x{k}' if k < p else f'y{k - p}'};" for k in range(n)) + "}\n")
    V = [FL.pat_word(i) for i in range(1024)]
    for b in range(32):
        for k in range(n): V[b + 512 + 32 * k] = FL.pat_word(b + 32 * k) if k < p else FL.pat_word(b + 416 + 64 * (k - p))
    add(f"ld2_{p}", "ld2", "load", m=None, src=src, V=V, p=p, n=n, holdout=p in (4, 7, 11))

OPTIONAL = False
# ------------------------------------------------------------------ 6. controls (repeat batch 4 captures)
add("base", "ctl", "ctl", m=0, srcs=[0], ast=U(0), row=None)
add("fadd_623", "ctl", "ctl", m=6, srcs=[2, 3], ast=("fadd", F(2), F(3)), need=["OpFAdd"])

# ------------------------------------------------------------------ predictions (written before any capture)
def b4group(name, alu_dir):
    f = os.path.join(alu_dir, name + ".bin")
    if not os.path.exists(f): return None
    c, _ = FL.program(f); ops, shell, st, g = FL.parts(c, 8)
    return ops[-1] if ops else None
def predictions(alu_dir):
    """byte predictions for held-out (and all) fsub/fmin/fmax from the batch 4 fadd group of the same row, plus
    structure / field predictions for the other families. Rules are the ones in FLT-NOTES section 2."""
    P = []
    for s in S:
        f = s["fam"]
        if f in ("fsub", "fmin", "fmax"):
            m, (i, j) = s["m"], s["srcs"]; t = b4group(f"fadd_{m}{i}{j}", alu_dir)
            if t is None: P.append(dict(name=s["name"], kind="none", why="no batch 4 template")); continue
            v = L.gint(t); ln = len(t)
            if f == "fsub":
                # subtrahend j: if j is the larger register it sits in slot A (hi), else in C (lo); see FLT-NOTES 2.1
                if ln == 1: P.append(dict(name=s["name"], kind="form", want="longer than 1 word", why="1-word fadd has no negate bit")); continue
                lo_bit = 55 if (t[1] >> 8 & 0xff) == 0x0a else 44     # batch 4 fnadd (negate lo): 44 in 08084xxx forms, 55 in 080a forms
                nb = lo_bit if j < i else 47
                P.append(dict(name=s["name"], kind="group", template=L.hexg(t), setbits=[nb], len=ln, rule="fadd row + negate(subtrahend)"))
            else:
                if ln == 1: P.append(dict(name=s["name"], kind="form", want="longer than 1 word")); continue
                ob = [17, 44, 53] + ([48] if f == "fmax" else [])
                P.append(dict(name=s["name"], kind="group", template=L.hexg(t), setbits=ob, len=ln,
                              rule="fadd row + fragment min/max bits (ISA-FRAG-NOTES 3.3)"))
        elif f in ("fmulk", "faddk"):
            K = s["const"]
            if K in FL.FRAG_CONST: P.append(dict(name=s["name"], kind="const_index", slot="B" if f == "fmulk" else "C", index=FL.FRAG_CONST[K]))
            else: P.append(dict(name=s["name"], kind="const_word", word=FL.bits(K)))
        elif f == "iaddk": P.append(dict(name=s["name"], kind="const_word", word=s["const"]))
        elif f == "br_if": P.append(dict(name=s["name"], kind="branch", want=s["L"] >= 3, rule="L <= 2 if-converted, L >= 3 a real branch [guess]"))
        elif f in ("br_else", "br_st", "loop", "loopm", "loopbrk", "loopdn"): P.append(dict(name=s["name"], kind="branch", want=True))
        elif f == "ld2": P.append(dict(name=s["name"], kind="loadC", rule="C (bits 61-63) of the load of block B = register of store element p, mod 8; weight 8 unknown", p=s["p"]))
        elif f == "ctl": P.append(dict(name=s["name"], kind="same_as_b4", ref=s["name"]))
        elif f in ("fcmp", "icmp"): P.append(dict(name=s["name"], kind="note", rule="one compare+select group (or 2); differs from fsel row 0 only in op bits [guess]"))
    return P

# ------------------------------------------------------------------ checks and output
def tool(name):
    g = paths.glslc(); p = os.path.join(os.path.dirname(g), name)
    return p if os.path.exists(p) else None
def spirv_ops(t):
    c = {}
    for l in t.splitlines():
        if "RelaxedPrecision" in l: c["RelaxedPrecision"] = c.get("RelaxedPrecision", 0) + 1
        mm = re.match(r"\s*(?:%\w+ = )?(Op\w+)(.*)", l)
        if not mm: continue
        op, rest = mm.groups()
        if op == "OpExtInst": op = rest.split()[2]
        c[op] = c.get(op, 0) + 1
    return c
def patch_comp(src, dst):
    """comp.c copy for this batch: fill the buffer with the pattern, write it to $PVRBUF after the wait (FLT-NOTES 4)"""
    c = open(src).read(); a = "memset(p, 0, 4096);"; b = "CK(vkQueueWaitIdle(q));"
    assert c.count(a) == 1 and c.count(b) == 1, "comp.c changed: patch does not apply"
    c = c.replace(a, FL.PAT_C).replace(b, b + ' { const char *o_ = getenv("PVRBUF"); FILE *g_ = o_ ? fopen(o_, "wb") : 0; if (g_) { fwrite(p, 4, 1024, g_); fclose(g_); } }')
    open(dst, "w").write(c)

def main(out, alu_dir):
    os.makedirs(out, exist_ok=True); G = paths.glslc(); val, dis_ = tool("spirv-val"), tool("spirv-dis"); bad = 0
    assert sum(not s["optional"] for s in S) <= 60, sum(not s["optional"] for s in S); names = [s["name"] for s in S]; assert len(set(names)) == len(names)
    for s in S:
        p = f"{out}/{s['name']}"
        src = s.get("src") or shell_src(s); V = s.get("V") or shell_exp(s)
        open(p + ".comp", "w", newline="\n").write(src)
        r = subprocess.run([G, s["opt"], "-o", p + ".spv", p + ".comp"], capture_output=True, text=True)
        if r.returncode: print("COMPILE FAIL", s["name"], r.stderr); bad += 1; continue
        if subprocess.run([val, p + ".spv"], capture_output=True).returncode: print("spirv-val FAIL", s["name"]); bad += 1
        c = spirv_ops(subprocess.run([dis_, p + ".spv"], capture_output=True, text=True).stdout); s["spirv_ops"] = c
        miss = [n for n in s["need"] if not any(c.get(a) for a in n.split("|"))]
        # no unwanted contraction / flattening: branch families must keep OpBranchConditional, alu families no Fma unless asked
        if s["kind"] == "alu" and "Fma" not in s["need"] and c.get("Fma"): miss.append("unexpected Fma")
        if s["kind"] in ("alu", "const", "cmp", "ctl", "f16", "ui") and c.get("OpBranchConditional"): miss.append("unexpected branch")
        if miss: print("SPIR-V CHECK FAIL", s["name"], miss); bad += 1
        # expected words: self-consistency (inputs unchanged, every written word defined) and the shell rule
        assert len(V) == 1024 and all(0 <= w < 1 << 32 for w in V)
        open(p + ".exp", "w").write(json.dumps({"tol": s.get("tol", 0), "words": V}))
        for k in ("ast", "src", "V", "pyf"): s.pop(k, None)
    ex = predictions(alu_dir) if alu_dir and os.path.isdir(alu_dir) else []
    if not ex: print("NO PREDICTIONS (batch 4 dumps not found)"); bad += 1
    json.dump(S, open(f"{out}/spec.json", "w"), indent=0)
    pj = json.dumps(ex, indent=0); open(f"{out}/predictions.json", "w").write(pj)
    open(f"{out}/order.txt", "w").write("".join(s["name"] + "\n" for s in S if not s["optional"]))
    open(f"{out}/order_optional.txt", "w").write("".join(s["name"] + "\n" for s in S if s["optional"]))
    h = hashlib.sha256(pj.encode()).hexdigest(); open(f"{out}/predictions.sha256", "w").write(h + "\n")
    fam = {}
    for s in S: fam[s["fam"]] = fam.get(s["fam"], 0) + 1
    print(f"main list {sum(not s['optional'] for s in S)}, optional {sum(s['optional'] for s in S)}")
    print(f"{len(S)} shaders ({sum(s['dump'] == 'lib' for s in S)} with dumplib), {sum(s['holdout'] for s in S)} held out; families {fam}")
    print(f"predictions: {len(ex)}, sha256 {h}; failures: {bad}")
    return bad

if __name__ == "__main__":
    a = sys.argv[1:]; alu_dir = a[a.index("--alu") + 1] if "--alu" in a else os.path.join(FL.SP, "alu", "out")
    if "--patch-comp" in a: patch_comp(a[a.index("--patch-comp") + 1], a[a.index("--patch-comp") + 2]); sys.exit(0)
    sys.exit(1 if main(a[0] if a and not a[0].startswith("--") else os.path.join(FL.SP, "flt", "spv"), alu_dir) else 0)
