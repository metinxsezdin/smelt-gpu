"""Batch flt2: compare / select / branches / UI ops (pvr/FLOW-NOTES.md). Offline generator, vendor driver only.
python3 flt2_gen.py SPDIR      (SPDIR = scratchpad flt2)
 compute FIT   -> SPDIR/fit/spv     (flt2_capture.sh OUT=SPDIR/fit)
 compute BLIND -> SPDIR/blind/spv   (OUT=SPDIR/blind; never read before flow.py freeze)
 fragment FIT  -> SPDIR/frag/{jobs.txt,push/f/NAME/*.spv}, fragment BLIND -> SPDIR/fblind/ (sh/runcap.py)
Every OUT gets predictions.json + .sha256, written here before any capture. Shell and helpers = flt_gen.py (batch 5),
imported, not changed. Base select row 30476 (2-group form in batch 5); one register changed per run; m=1 runs are
shape probes (8-group form) on purpose. Branch bodies store to memory (side effects) so they cannot be if-converted."""
import hashlib, json, os, shutil, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import flt_gen as G, flt_lib as FL, paths  # noqa: E402  (importing flt_gen only defines its batch-5 list)

S = []
def add(name, fam, **kw):
    d = dict(name=name, fam=fam, kind=fam, m=None, srcs=[], n=8, holdout=False, dump="small", opt="-O", need=[], optional=False, blind=False)
    d.update(kw); S.append(d)
F, U = G.F, G.U
uf = lambda r, i: FL.flt(r[i]); s32 = lambda x: x - (1 << 32) if x >> 31 else x

# ---------------------------------------------------------------- 1. select register sweep (base m=3 i=0 j=4 k=7 l=6)
BASE = dict(m=3, i=0, j=4, k=7, l=6)
def sel(name, fam, q, cond="lt", typ="f", blind=False, **kw):
    m, i, j, k, l = (q[x] for x in "mijkl")
    a = {"f": (F(i), F(j)), "u": (U(i), U(j))}[typ]
    add(name, fam, kind="cmp", m=m, srcs=[i, j, k, l], q=q, cond=cond, typ=typ, ast=("sel", (cond, *a), U(k), U(l)), need=["OpSelect"], blind=blind, **kw)
sel("sel_base", "sel", BASE)
for f, vals in (("i", (1, 2)), ("j", (5, 2)), ("k", (5, 2)), ("l", (2, 1)), ("m", (2, 0))):
    for v in vals:
        q = dict(BASE); q[f] = v
        if len(set(q[x] for x in "ijkl")) < 4: continue
        sel(f"sel_{f}{v}", "sel", q)
sel("sel_m1a", "selm1", dict(BASE, m=1), probe="8-group form")
sel("sel_m1b", "selm1", dict(m=1, i=5, j=4, k=7, l=6), probe="8-group form")
# ---------------------------------------------------------------- 2. conditions on the base row
for c in ("le", "gt", "ge", "eq", "ne"): sel(f"fc_{c}", "fcond", BASE, cond=c)
for c in ("lt", "le", "gt", "ge", "eq"): sel(f"uc_{c}", "ucond", BASE, cond=c, typ="u")
def isel(name, c, q, blind=False):
    m, i, j, k, l = (q[x] for x in "mijkl"); op = dict(lt="<", le="<=", gt=">", ge=">=")[c]
    add(name, "icond", kind="cmp", m=m, srcs=[i, j, k, l], q=q, cond=c, typ="i", blind=blind, need=["OpSelect"],
        src_expr=f"((int(r{i}){op}int(r{j}))?r{k}:r{l})",
        pyf=lambda r: r[k] if G.CMP[c](s32(r[i]), s32(r[j])) else r[l])
for c in ("lt", "le", "gt", "ge"): isel(f"ic_{c}", c, BASE)
# ---------------------------------------------------------------- 3. constant operands
m, i, k, l = 3, 0, 7, 6
for nm, K in (("kf05", 0.5), ("kf3", 3.0), ("kf7", 7.0)):
    add(f"selk_{nm}", "selk", kind="cmp", m=m, srcs=[i, k, l], const=K, need=["OpSelect"],
        src_expr=f"((uintBitsToFloat(r{i})<{K!r})?r{k}:r{l})", pyf=lambda r, K=K: r[k] if uf(r, i) < K else r[l])
for nm, K in (("ku5", 5), ("kubig", 100000)):
    add(f"selk_{nm}", "selk", kind="cmp", m=m, srcs=[i, k, l], const=K, need=["OpSelect"],
        src_expr=f"((r{i}<{K}u)?r{k}:r{l})", pyf=lambda r, K=K: r[k] if r[i] < K else r[l])
add("selk_r1", "selk", kind="cmp", m=3, srcs=[0, 4, 7], need=["OpSelect"],
    src_expr="((uintBitsToFloat(r0)<uintBitsToFloat(r4))?r7:1065353216u)",
    pyf=lambda r: r[7] if uf(r, 0) < uf(r, 4) else FL.bits(1.0))
# ---------------------------------------------------------------- 4. UI ops (one register changed per pair)
import math
def ui(name, fam, m, srcs, ex, py, tol=0, blind=False):
    add(name, fam, kind="ui", m=m, srcs=srcs, src_expr=f"floatBitsToUint({ex})", pyf=py, tol=tol, blind=blind, need=[])
X = lambda i: f"uintBitsToFloat(r{i})"
for (mm, a) in ((3, 2), (3, 6)): ui(f"sat_{mm}{a}", "sat", mm, [a], f"clamp({X(a)},0.0,1.0)", lambda r, a=a: FL.bits(min(max(uf(r, a), 0.0), 1.0)))
pass  # ui("sat_add_345", "sat", 3, [4, 5], f"clamp({X(4)}+{X(5)},0.0,1.0)", lambda r: FL.bits(min(max(FL.fadd(uf(r, 4), uf(r, 5)), 0.0), 1.0)))
pass  # ui("clamp_m12_32", "sat", 3, [2], f"clamp({X(2)},-1.0,2.0)", lambda r: FL.bits(min(max(uf(r, 2), -1.0), 2.0)))
for (mm, a) in ((0, 1), (0, 3)): ui(f"floor_{mm}{a}", "floor", mm, [a], f"floor({X(a)})", lambda r, a=a: FL.bits(math.floor(uf(r, a))))
for (mm, a) in ((2, 3), (2, 7)): ui(f"fract_{mm}{a}", "fract", mm, [a], f"fract({X(a)})", lambda r, a=a: FL.bits(uf(r, a) - math.floor(uf(r, a))))
def mixpy(r, a, b, c): t = uf(r, c) - math.floor(uf(r, c)); return FL.bits(uf(r, a) + (uf(r, b) - uf(r, a)) * t)
for (mm, a, b, c) in ((3, 4, 7, 0), (3, 4, 7, 1)):
    ui(f"mix_{mm}{a}{b}{c}", "mix", mm, [a, b, c], f"mix({X(a)},{X(b)},fract({X(c)}))", lambda r, a=a, b=b, c=c: mixpy(r, a, b, c), tol=4)
# ---------------------------------------------------------------- 5. branches with side effects (stores in the bodies)
COND = G.COND
def stores(T, base):   # T dependent integer ops, each result stored: v[b+base+32t] = x
    g = ""; f = []
    for t in range(T):
        j = 3 + t % 4; op = "*" if t % 2 == 0 else "+"; g += f"x=x{op}r{j};v[b+{base + 32 * t}u]=x;"; f.append((op, j))
    def py(V, b, r, x):
        for t, (op, j) in enumerate(f):
            x = (x * r[j] if op == "*" else x + r[j]) & 0xffffffff; V[b + base + 32 * t] = x
    return g, py
def br(name, T, E, blind=False, nest=False, ret=False):
    gt, pt = stores(T, 544); ge_, pe = stores(E, 544 + 32 * T) if E else ("", None)
    if nest:
        gi, pi = stores(2, 544 + 32 * (T + E))
        gt = gt + f"[[dont_flatten]] if(r5>r6){{uint y=x;{gi.replace('x', 'y')}}}"
    body = f"uint x=r2;[[dont_flatten]] if({COND}){{{gt}}}" + (f"else{{x=r7;{ge_}}}" if E else "")
    if ret: body = f"uint x=r2;[[dont_flatten]] if({COND}){{{gt}return;}}" + f"x=r7;{ge_}"
    src = G.HDR + "uint b=gl_LocalInvocationIndex;" + "".join(f"uint r{k}=v[b+{32 * k}u];" for k in range(8)) + \
        "".join(f"v[b+{256 + 32 * k}u]=r{k};" for k in range(8)) + body + "}\n"
    def fn(V, b, r):
        for k in range(8): V[b + 256 + 32 * k] = r[k]
        if G.cnd(r):
            pt(V, b, r, r[2])
            if nest and r[5] > r[6]:
                x = r[2]
                for (op, j) in [("*", 3), ("+", 4)][:0]: pass
                gi_, pi_ = stores(T, 0); xx = r[2]
                for t in range(T): j = 3 + t % 4; xx = (xx * r[j] if t % 2 == 0 else xx + r[j]) & 0xffffffff
                pi(V, b, r, xx)
        elif E: pe(V, b, r, r[7])
    V = [FL.pat_word(i) for i in range(1024)]
    for b in range(32): fn(V, b, [FL.pat_word(b + 32 * k) for k in range(8)])
    add(name, "nest" if nest else "ret" if ret else "br", kind="branch", src=src, V=V, T=T, E=E, blind=blind, need=["OpBranchConditional"])
for T, E in ((2, 0), (6, 0), (2, 2), (6, 2), (2, 6), (10, 2)): br(f"br_t{T}e{E}", T, E)
br("nest_t2", 2, 2, nest=True); br("nest_t6", 6, 2, nest=True)
br("ret_t2e2", 2, 2, ret=True); br("ret_t6e4", 6, 4, ret=True)
# ---------------------------------------------------------------- 6. compute BLIND (scored once, after freeze)
sel("B_sel_i5k1", "sel", dict(BASE, i=5, k=1), blind=True)
sel("B_sel_j2l5", "sel", dict(BASE, j=2, l=5), blind=True)
sel("B_sel_m0k5", "sel", dict(BASE, m=0, k=5), blind=True)
sel("B_sel_m1c", "selm1", dict(m=1, i=0, j=4, k=5, l=6), blind=True, probe="8-group form")
sel("B_uc_le_i2", "ucond", dict(BASE, i=2), cond="le", typ="u", blind=True)
sel("B_fc_ge_l2", "fcond", dict(BASE, l=2), cond="ge", blind=True)
isel("B_ic_gt_j5", "gt", dict(BASE, j=5), blind=True)
ui("B_floor_02", "floor", 0, [2], f"floor({X(2)})", lambda r: FL.bits(math.floor(uf(r, 2))), blind=True)
ui("B_fract_25", "fract", 2, [5], f"fract({X(5)})", lambda r: FL.bits(uf(r, 5) - math.floor(uf(r, 5))), blind=True)
ui("B_sat_31", "sat", 3, [1], f"clamp({X(1)},0.0,1.0)", lambda r: FL.bits(min(max(uf(r, 1), 0.0), 1.0)), blind=True)
br("B_br_t4e4", 4, 4, blind=True); br("B_br_t8e2", 8, 2, blind=True)
br("B_br_t4e0", 4, 0, blind=True)

# ---------------------------------------------------------------- 7. fragment (captri, push colour c; condition always true)
FH = '#version 450\n#extension GL_EXT_control_flow_attributes : enable\nlayout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\nlayout(location = 0) out vec4 o;\n'
def fbody(L, v="x"):   # L ops that keep the value (to 1 byte after unorm8): alternately +0.5 and -0.5
    return "".join(f"{v}={v}{'+' if t % 2 == 0 else '-'}0.5;" for t in range(L)) + ("" if L % 2 == 0 else f"{v}={v}-0.5;")
def frag(name, cond, T, E, blind=False, sel_=False):
    cnd = {"uni": "p.c.x>0.0", "var": "gl_FragCoord.x>-1.0"}[cond]
    if sel_: m = f"o=({cnd})?p.c:p.c.yxzw;"
    else: m = f"vec4 x=p.c;[[dont_flatten]] if({cnd}){{{fbody(T)}}}" + (f"else{{x=p.c.yxzw;{fbody(E)}}}" if E else "") + "o=x;"
    S.append(dict(name=name, fam="frag", kind="frag", cond=cond, T=T, E=E, sel=sel_, blind=blind, src=FH + "void main(){" + m + "}\n"))
frag("fr_sel_uni", "uni", 0, 0, sel_=True); frag("fr_sel_var", "var", 0, 0, sel_=True)
for c in ("uni", "var"):
    for T, E in ((2, 0), (2, 2), (8, 2), (2, 8)): frag(f"fr_{c}_t{T}e{E}", c, T, E)
frag("B_fr_uni_t4e4", "uni", 4, 4, blind=True); frag("B_fr_var_t4e4", "var", 4, 4, blind=True)
frag("B_fr_var_t6e2", "var", 6, 2, blind=True); frag("B_fr_uni_t2e6", "uni", 2, 6, blind=True)

# ---------------------------------------------------------------- predictions (rules from FLT-NOTES 5.2 / FLOW-NOTES 1, before capture)
FCMP = {"lt": [44, 48, 49], "le": [44, 49], "gt": [49], "eq": [48], "ne": []}
def pred(s):
    f = s["fam"]
    if s["kind"] == "cmp" and "q" in s:
        q = s["q"]; P = dict(name=s["name"], compare=dict(A=q["i"], C=q["j"]), select=dict(dst=q["m"], A=q["l"], C=q["k"]),
                             groups=8 if q["m"] == 1 else 2, rule="FLT-NOTES 5.2 fields; m=1 -> 8-group form (FLOW-NOTES 1)")
        if s["typ"] == "f": P["cond_bits"] = FCMP.get(s["cond"], "unknown (ge not seen)")
        else: P["cond_bits"] = "unknown (integer compare group differs, FLT-NOTES 5.2)"
        return P
    if f == "selk": return dict(name=s["name"], rule="constant in slot A with bits 11, 19, 28 set (FLOW-NOTES 2) [guess for compares]")
    if s["kind"] == "ui": return dict(name=s["name"], rule="convert-form group, A=0, C=source, bit 17 (FLT-NOTES 5.2) for sat/floor; fract op bits 7+13")
    if s["kind"] == "branch": return dict(name=s["name"], rule="store in a body: real jump group(s) (4-word, ...04000080), offset grows with the skipped body")
    if s["kind"] == "frag": return dict(name=s["name"], rule="sel: if-converted; T+E >= 4: a jump; uniform and varying conditions differ in the compare source only")
def main(out):
    glc = G.paths.glslc(); val, dis = G.tool("spirv-val"), G.tool("spirv-dis"); bad = 0
    names = [s["name"] for s in S]; assert len(set(names)) == len(names)
    nc = sum(s["kind"] != "frag" for s in S); nf = len(S) - nc
    assert nc + nf <= 78, (nc, nf)
    for sub in ("fit", "blind", "frag", "fblind"): shutil.rmtree(f"{out}/{sub}", ignore_errors=True)
    lists = {}
    for s in S:
        if s["kind"] == "frag":
            sub = "fblind" if s["blind"] else "frag"; d = f"{out}/{sub}/push/f/{s['name']}"; os.makedirs(d, exist_ok=True)
            open(d + "/tri.frag", "w").write(s.pop("src"))
            shutil.copy(os.path.join(paths.D, "sh", "tri.vert"), d + "/tri.vert")
            for x in ("tri.frag", "tri.vert"):
                r = subprocess.run([glc, "-o", f"{d}/{x}.spv", f"{d}/{x}"], capture_output=True, text=True)
                if r.returncode: print("COMPILE FAIL", s["name"], r.stderr); bad += 1
            c = G.spirv_ops(subprocess.run([dis, f"{d}/tri.frag.spv"], capture_output=True, text=True).stdout)
            if not s["sel"] and not c.get("OpBranchConditional"): print("NO BRANCH", s["name"]); bad += 1
            lists.setdefault(sub, []).append(f"{s['name']} va colour=0xc3965a21 tol=1 dir=f/{s['name']}")
            continue
        sub = "blind" if s["blind"] else "fit"; os.makedirs(f"{out}/{sub}/spv", exist_ok=True); p = f"{out}/{sub}/spv/{s['name']}"
        src = s.get("src") or G.shell_src(s); V = s.get("V") or G.shell_exp(s)
        open(p + ".comp", "w").write(src)
        r = subprocess.run([glc, "-O", "-o", p + ".spv", p + ".comp"], capture_output=True, text=True)
        if r.returncode: print("COMPILE FAIL", s["name"], r.stderr); bad += 1; continue
        if subprocess.run([val, p + ".spv"], capture_output=True).returncode: print("spirv-val FAIL", s["name"]); bad += 1
        c = G.spirv_ops(subprocess.run([dis, p + ".spv"], capture_output=True, text=True).stdout); s["spirv_ops"] = c
        if s["kind"] == "branch" and not c.get("OpBranchConditional"): print("NO BRANCH", s["name"]); bad += 1
        if s["kind"] in ("cmp", "ui") and c.get("OpBranchConditional"): print("UNEXPECTED BRANCH", s["name"]); bad += 1
        open(p + ".exp", "w").write(json.dumps({"tol": s.get("tol", 0), "words": V}))
        lists.setdefault(sub, []).append(s["name"])
        for k in ("ast", "src", "V", "pyf"): s.pop(k, None)
    for sub, L_ in lists.items():
        d = f"{out}/{sub}" + ("" if sub in ("frag", "fblind") else "/spv"); os.makedirs(d, exist_ok=True)
        SS = [s for s in S if s["name"] in [x.split()[0] for x in L_]]
        for s in SS: s.pop("pyf", None); s.pop("ast", None)
        json.dump(SS, open(f"{d}/spec.json", "w"), indent=0, default=str)
        if sub in ("frag", "fblind"): open(f"{d}/jobs.txt", "w").write("\n".join(L_) + "\n")
        else: open(f"{d}/order.txt", "w").write("\n".join(L_) + "\n"); open(f"{d}/order_optional.txt", "w").write("")
        pj = json.dumps([pred(s) for s in SS], indent=0); open(f"{d}/predictions.json", "w").write(pj)
        open(f"{d}/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print({k: len(v) for k, v in lists.items()}, "total", sum(len(v) for v in lists.values()), "failures", bad)
    return bad
if __name__ == "__main__":
    sys.exit(1 if main(sys.argv[1] if len(sys.argv) > 1 else os.path.join(FL.SP, "flt2")) else 0)
