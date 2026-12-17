"""Batch flt3: fragment compare + select from field rules (pvr/FLOW-NOTES.md section 8). Offline generator, vendor driver
only (captri + vadump_gfx through sh/runcap.py). NOT RUN until the coordinator says so.
python3 flt3_gen.py SPDIR   (SPDIR = scratchpad flt3) -> SPDIR/fit and SPDIR/blind, each with jobs.txt, push/f/NAME/*.spv,
spec.json, predictions.json + sha256 (written here, before any capture). Blind dumps go to their own folder.
Values: push colour c = (0x21, 0x5a, 0x96, 0xc3)/255 (uniform), gl_FragCoord.x in [0.5, 31.5] (varying),
literals (constant), t = c.x*c.y (temp). Every condition has the same truth at every pixel, so the picture is one
colour: the expected word is computed here (expect=)."""
import hashlib, json, os, shutil, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import paths  # noqa: E402

CB = (0x21, 0x5a, 0x96, 0xc3); CV = [b / 255 for b in CB]; CH = "xyzw"
OPS = dict(lt="<", le="<=", gt=">", ge=">=", eq="==", ne="!=")
PY = dict(lt=lambda a, b: a < b, le=lambda a, b: a <= b, gt=lambda a, b: a > b, ge=lambda a, b: a >= b, eq=lambda a, b: a == b, ne=lambda a, b: a != b)
OPER = {  # name: (GLSL, value range (lo, hi) over all pixels)
    "U": ("p.c.x", (CV[0], CV[0])), "U2": ("p.c.y", (CV[1], CV[1])), "F": ("gl_FragCoord.x", (0.5, 31.5)),
    "T": ("(p.c.x*p.c.y)", (CV[0] * CV[1], CV[0] * CV[1])),
    "K05": ("0.5", (0.5, 0.5)), "K2": ("2.0", (2.0, 2.0)), "K03": ("0.3", (0.3, 0.3)), "K7": ("7.0", (7.0, 7.0)),
    "K0": ("0.0", (0.0, 0.0)), "K100": ("100.0", (100.0, 100.0)), "Km1": ("-1.0", (-1.0, -1.0))}
def truth(c, a, b):
    (al, ah), (bl, bh) = OPER[a][1], OPER[b][1]
    t = {PY[c](x, y) for x in (al, ah) for y in (bl, bh)}
    if c in ("eq", "ne") and (al != ah or bl != bh): t = {PY[c](al, bl)} if not (bl <= al <= bh or bl <= ah <= bh) else {True, False}
    assert len(t) == 1, (c, a, b); return t.pop()
FH = ('#version 450\n#extension GL_EXT_control_flow_attributes : enable\nlayout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\n'
      'layout(location = 0) out vec4 o;\n')
S = []
def add(name, src, out_bytes, blind=False, extra="", **kw):
    w = sum(b << 8 * i for i, b in enumerate(out_bytes))
    S.append(dict(name=name, src=src, expect=w, blind=blind, extra=extra, **kw))

# 1. f32 compares: six conditions x operand pairs; output c when the condition holds, c.yxzw otherwise (picture exact)
SW = lambda: (CB[1], CB[0], CB[2], CB[3])
def cmp(name, c, a, b, blind=False):
    t = truth(c, a, b)
    src = FH + f"void main(){{o=({OPER[a][0]}{OPS[c]}{OPER[b][0]})?p.c:p.c.yxzw;}}\n"
    add(name, src, CB if t else SW(), blind, kind="cmp", cond=c, a=a, b=b, taken=t)
PAIRS = [("U", "K05"), ("F", "K100"), ("U", "U2"), ("T", "K05")]
for c in OPS:
    for a, b in PAIRS: cmp(f"c_{c}_{a}{b}", c, a, b, blind=(c, a) in (("le", "F"), ("ge", "U"), ("eq", "T"), ("ne", "F"), ("gt", "T"), ("lt", "U")))
# constant marker / index in a compare (uniform vs constant)
for k in ("K2", "K03", "K7", "K0", "Km1"): cmp(f"k_{k}", "lt", "U", k, blind=k == "K7")
# 2. selects of 1, 3, 4 channels; one source component changed at a time (condition: uniform lt constant, true)
def sel(name, tch, fch, n, blind=False):
    o = []; ob = []
    for i in range(4):
        if i < n: o.append(f"((p.c.x<0.5)?p.c.{tch[i]}:p.c.{fch[i]})"); ob.append(CB[CH.index(tch[i])])
        else: o.append(f"p.c.{CH[i]}"); ob.append(CB[i])
    add(name, FH + f"void main(){{o=vec4({','.join(o)});}}\n", ob, blind, kind="sel", t=tch, f=fch, n=n)
for t in "yzw": sel(f"s1_t{t}", t + "yzw", "x" + "yzw", 1)          # true source changed
for f in "zw": sel(f"s1_f{f}", "y" + "yzw", f + "yzw", 1)             # false source changed
sel("s3_base", "yzx", "zxy", 3); sel("s3_t", "wzx", "zxy", 3); sel("s3_f", "yzx", "wxy", 3)
sel("s4_base", "yzwx", "wxyz", 4); sel("s4_t", "zzwx", "wxyz", 4); sel("s4_f", "yzwx", "xxyz", 4)
sel("B_s1_tw_fz", "w" + "yzw", "z" + "yzw", 1, blind=True); sel("B_s3_tf", "wzx", "wxy", 3, blind=True); sel("B_s4_t", "wzwx", "wxyz", 4, blind=True)
# 3. integer compares on the uniform (function constants / flags style)
def icmp(name, expr, t, blind=False):
    add(name, FH + f"void main(){{o=({expr})?p.c:p.c.yxzw;}}\n", CB if t else SW(), blind, kind="icmp")
ux, uy = (CB[0] / 255, CB[1] / 255)
icmp("i_ult", "floatBitsToUint(p.c.x)<floatBitsToUint(p.c.y)", True)
icmp("i_slt", "floatBitsToInt(p.c.x)<floatBitsToInt(p.c.y)", True)
icmp("i_ueq", "floatBitsToUint(p.c.x)==floatBitsToUint(p.c.y)", False)
icmp("B_i_sge", "floatBitsToInt(p.c.x)>=floatBitsToInt(p.c.y)", False, blind=True)
# 4. bodies that cannot fold: a texture read in one branch (solid texture = c, so both sides give c)
TX = "layout(set = 0, binding = 0) uniform sampler2D s;\n"
for nm, cond, bl in (("x_var", "gl_FragCoord.x<100.0", False), ("x_uni", "p.c.x<0.5", False), ("x_var_else", "gl_FragCoord.x>100.0", False), ("B_x_var2", "gl_FragCoord.y<100.0", True)):
    add(nm, FH.replace("void", "") + TX + f"void main(){{vec4 x;[[dont_flatten]] if({cond}){{x=texture(s,gl_FragCoord.xy/32.0);}}else{{x=p.c;}}o=x;}}\n",
        CB, bl, extra="tex=1 texcol=0xc3965a21", kind="tex")

def pred(s):
    FC = {"lt": (1, 1, 1), "le": (1, 0, 1), "gt": (0, 0, 1), "ge": (0, 1, 1), "eq": (0, 1, 0), "ne": (0, 0, 0)}
    if s["kind"] == "cmp": return dict(name=s["name"], cond_bits_44_48_49=FC[s["cond"]], bit45=1, const_marker_bit2=int(s["b"].startswith("K")),
                                       rule="compute compare word 1 (FLOW-NOTES 4.1, 8): same condition bits in fragment")
    if s["kind"] == "sel": return dict(name=s["name"], rule="one select group per selected channel; A = false source, C = true source (compute rule)")
    if s["kind"] == "icmp": return dict(name=s["name"], rule="integer compare group + fused select (compute 4.2) [guess]")
    return dict(name=s["name"], rule="texture in one branch: real control groups (..1c/..9c) appear")
def main(out):
    g = paths.glslc(); bad = 0
    assert len(S) <= 60 and sum(s["blind"] for s in S) >= 14, (len(S), sum(s["blind"] for s in S))
    for sub in ("fit", "blind"): shutil.rmtree(f"{out}/{sub}", ignore_errors=True)
    cap6 = os.path.join(os.path.dirname(out), "cap6", "push")
    for sub in ("fit", "blind"):
        SS = [s for s in S if s["blind"] == (sub == "blind")]; J = []
        os.makedirs(f"{out}/{sub}/push", exist_ok=True)
        for b in ("captri", "vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(cap6, b), f"{out}/{sub}/push/")
        for s in SS:
            d = f"{out}/{sub}/push/f/{s['name']}"; os.makedirs(d)
            open(d + "/tri.frag", "w").write(s["src"]); shutil.copy(os.path.join(paths.D, "sh", "tri.vert"), d + "/tri.vert")
            for x in ("tri.frag", "tri.vert"):
                r = subprocess.run([g, "-o", f"{d}/{x}.spv", f"{d}/{x}"], capture_output=True, text=True)
                if r.returncode: print("COMPILE FAIL", s["name"], r.stderr); bad += 1
            J.append(f"{s['name']} va colour=0x{sum(b << 8 * i for i, b in enumerate(CB)):08x} expect=0x{s['expect']:08x} tol=1 {s['extra']} dir=f/{s['name']}".replace("  ", " "))
        open(f"{out}/{sub}/jobs.txt", "w").write("\n".join(J) + "\n")
        json.dump([{k: v for k, v in s.items() if k != "src"} for s in SS], open(f"{out}/{sub}/spec.json", "w"), indent=0)
        pj = json.dumps([pred(s) for s in SS], indent=0); open(f"{out}/{sub}/predictions.json", "w").write(pj)
        open(f"{out}/{sub}/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(f"{len(S)} runs, {sum(s['blind'] for s in S)} blind; failures {bad}"); return bad
if __name__ == "__main__":
    sys.exit(1 if main(sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.environ.get("PVR_SCRATCH", "/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad"), "flt3")) else 0)
