"""Batch blur3: our own fragment shader with the shape of the blur 020335d65f (shape from our IR summary by
a48954cef083cbd35; our own source and numbers, nothing from the recording). Variants A (template) and B (held-out
literals). Vendor driver only: captri12v (pvr/captri12v.c = blur1 captri12u + UBO words 2/4/8 set by ubol/ubox/uboy).
Shape: s0 = textureLod(t, uv, L); s_i = textureLod(t, uv + U * k_i, L), U = (UBO word 4, UBO word 8), L = UBO word 2;
o = (((gA*wA) + (s6*wc)) + (gB*wB)) + (gC*wC), gA = ((s5+s2)+s7)+s10, gB = ((s3+s1)+s9)+s11, gC = ((s4+s0)+s8)+s12
(order from our IR); s6 = centre from uv. One BGRA8 output. Texture 4x4 grad with ONE mip level (captri has no mip upload), so L must be 0
and the LOD source is not exercised by the picture.  python3 blur_gen.py SPDIR (needs SPDIR/captri12v)"""
import hashlib, json, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import sample_gen as G  # noqa: E402
import paths  # noqa: E402
from gentex import sample_word  # noqa: E402
UV = (G.U0, G.V0); U = (0.2, 0.15)
GROUPS = [(5, 2, 7, 10), (3, 1, 9, 11), (4, 0, 8, 12)]; CENTRE = 6  # order from our IR (a48954cef083cbd35)
HD = ("#version 450\nlayout(set = 0, binding = 0) uniform sampler2D t;\n"
      "layout(set = 0, binding = 3) uniform B { vec4 a; vec4 b; vec4 c; vec4 d; } u;\n" + G.VIN + G.OUT)
def variant(name, targets, w):
    """targets: 12 coordinates for the non-centre samples in program order; w = (wA, wc, wB, wC)"""
    idx = [i for i in range(13) if i != CENTRE]
    k = {i: (round((x - UV[0]) / U[0], 5), round((y - UV[1]) / U[1], 5)) for i, (x, y) in zip(idx, targets)}
    co = {CENTRE: UV}; co.update({i: (U[0] * k[i][0] + UV[0], U[1] * k[i][1] + UV[1]) for i in idx})
    tx = {i: G.tb(sample_word(x, y, 4, 4)) for i, (x, y) in co.items()}
    L = "u.a.z"; Us = "vec2(u.b.x, u.c.x)"
    body = "".join(f"vec4 s{i} = textureLod(t, v0.xy, {L}); " if i == CENTRE else
                   f"vec4 s{i} = textureLod(t, {Us} * vec2({k[i][0]}, {k[i][1]}) + v0.xy, {L}); " for i in range(13))
    gs = [f"(((s{g[0]} + s{g[1]}) + s{g[2]}) + s{g[3]})" for g in GROUPS]
    wA, wc, wB, wC = w
    body += f"o = ((({gs[0]} * {wA}) + (s{CENTRE} * {wc})) + ({gs[1]} * {wB})) + ({gs[2]} * {wC});"
    gsum = lambda g, c: sum(tx[j][c] for j in g)
    exp = [gsum(GROUPS[0], c) * wA + tx[CENTRE][c] * wc + gsum(GROUPS[1], c) * wB + gsum(GROUPS[2], c) * wC for c in range(4)]
    return dict(name=name, frag=HD + "void main() { " + body + " }\n", expect=G.W(exp), k=[k[i] for i in idx], w=w)
# texel centres +- small, so the coordinate sits well inside a texel; distinct offsets and weights (no table values)
TA_ = [(0.11, 0.86), (0.37, 0.13), (0.61, 0.39), (0.89, 0.62), (0.14, 0.36), (0.38, 0.88), (0.64, 0.11), (0.86, 0.37),
       (0.12, 0.63), (0.36, 0.61), (0.63, 0.87), (0.87, 0.14)]
TB_ = [(0.87, 0.39), (0.13, 0.11), (0.39, 0.64), (0.62, 0.86), (0.88, 0.12), (0.11, 0.62), (0.36, 0.37), (0.64, 0.63),
       (0.37, 0.89), (0.86, 0.88), (0.14, 0.14), (0.61, 0.36)]
S = [variant("blurA", TA_, [0.071, 0.19, 0.053, 0.083]), variant("blurB", TB_, [0.047, 0.23, 0.067, 0.059])]
# Batch blurC: the real blur's own offset pattern (signs and zeros from a48954cef083cbd35): 8 axes add a literal 0,
# 16 axes are U.axis * k with k = +-a or +-b (b about 2a); uniforms where the real buffer has them (LOD byte 0,
# U.x byte 4, U.y byte 8; captri12v ubomap=1); own odd values a, b, U, weights (no plausible table value).
# Weight size order as the real one: wc > wA > wB > wC. Log mode, linear target.
KA, KB = 0.0833, 0.1671; UC = (2.1, 1.9); WC_ = dict(wA=0.0943, wc=0.2117, wB=0.0661, wC=0.0379)
PAT = {0: ("-b", "0"), 1: ("-a", "-a"), 2: ("-a", "0"), 3: ("-a", "+a"), 4: ("0", "-b"), 5: ("0", "-a"),
       7: ("0", "+a"), 8: ("0", "+b"), 9: ("+a", "-a"), 10: ("+a", "0"), 11: ("+a", "+a"), 12: ("+b", "0")}
# Batch blurD: C with the sign of every a flipped (b, zeros, sum, registers, literals unchanged). Each a-sample moves to
# its mirror within the same group, so the group sets and the picture equal C's; the program differs only in the signs.
PATD = {i: tuple(("+a" if t == "-a" else "-a" if t == "+a" else t) for t in xy) for i, xy in PAT.items()}
def kval(t): return 0.0 if t == "0" else (1 if t[0] == "+" else -1) * (KA if t[1] == "a" else KB)
def variantC(name="blurC"):
    L = "u.a.x"; Ux = ("u.a.y", "u.a.z")
    def ax(i, c):
        t = PAT[i][c]; v = "v0." + "xy"[c]
        return f"0.0 + {v}" if t == "0" else f"{Ux[c]} * {kval(t)} + {v}"
    body = "".join(f"vec4 s{i} = textureLod(t, v0.xy, {L}); " if i == CENTRE else
                   f"vec4 s{i} = textureLod(t, vec2({ax(i, 0)}, {ax(i, 1)}), {L}); " for i in range(13))
    gs = [f"(((s{g[0]} + s{g[1]}) + s{g[2]}) + s{g[3]})" for g in GROUPS]
    w = WC_
    body += f"o = ((({gs[0]} * {w['wA']}) + (s{CENTRE} * {w['wc']})) + ({gs[1]} * {w['wB']})) + ({gs[2]} * {w['wC']});"
    co = {i: (UV[0] + (UC[0] * kval(PAT[i][0]) if PAT[i][0] != "0" else 0.0),
              UV[1] + (UC[1] * kval(PAT[i][1]) if PAT[i][1] != "0" else 0.0)) for i in PAT}
    co[CENTRE] = UV
    for i, (x, y) in co.items():   # every coordinate inside the texture and away from texel edges (nearest)
        assert 0 < x < 1 and 0 < y < 1 and min(abs(x * 4 - round(x * 4)), abs(y * 4 - round(y * 4))) > 0.08, (i, x, y)
    tx = {i: G.tb(sample_word(x, y, 4, 4)) for i, (x, y) in co.items()}
    gsum = lambda g, c: sum(tx[j][c] for j in g)
    exp = [gsum(GROUPS[0], c) * w['wA'] + tx[CENTRE][c] * w['wc'] + gsum(GROUPS[1], c) * w['wB'] + gsum(GROUPS[2], c) * w['wC'] for c in range(4)]
    return dict(name=name, frag=HD.replace("vec4 a; vec4 b; vec4 c; vec4 d;", "vec4 a;") + "void main() { " + body + " }\n",
                expect=G.W(exp), exp=exp, co=co)
def mainC(out, name="blurC"):
    g = paths.glslc(); s = variantC(name); d0 = f"{out}/run"; guard(d0); shutil.rmtree(d0, ignore_errors=True)
    d = f"{d0}/push/tex/{name}"; os.makedirs(d); shutil.copy(f"{out}/captri12v", d0 + "/push/captri")
    for bn in ("vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(os.path.dirname(out), "cap9", "push", bn), d0 + "/push/")
    for fn, txt, st in (("tri.vert", G.vert(G.VXY), "vert"), ("tri.frag", s["frag"], "frag")):
        open(f"{d}/{fn}", "w").write(txt)
        r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
        if r.returncode: print("COMPILE FAIL", r.stderr[:400]); return 1
    open(d0 + "/jobs.txt", "w").write(f"{name} log {G.G4} format=bgra8 tiling=linear ubo=1 ubomap=1 ubol=0 ubox={UC[0]} uboy={UC[1]} expect=0x{s['expect']:08x} tol=2 dir=tex/{name}\n")
    pj = json.dumps({name: dict(expect=f"0x{s['expect']:08x}", a=KA, b=KB, U=UC, w=WC_)})
    open(d0 + "/predictions.json", "w").write(pj); open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(name, "expect 0x%08x" % s["expect"], [round(x, 4) for x in s["exp"]]); return 0
def guard(d0):
    """refuse to overwrite a run folder that already holds a capture"""
    if os.path.isdir(d0 + "/out"): sys.exit(f"{d0}/out exists: refusing to overwrite a captured run")
def mainD(out):
    global PAT
    PAT = PATD; return mainC(out, "blurD")
# Batch taps (proof captures for an own, unscheduled blur encoding): o = sum_i textureLod(t, U * k_i + uv, L) * w_i
# for N = 1, 2, 3 taps (accumulated in source order), uniforms as the real buffer (L byte 0, U.x 4, U.y 8), own odd
# literals, log mode, linear target. Proves per tap: the U*k+uv coordinate form, the sample's result register as the
# number of taps grows (3 needed to see a rotation), the accumulate form and the write word of each program.
TAPS = [(0.1119, -0.1342, 0.4111), (-0.1167, 0.1289, 0.2903), (0.2405, -0.2553, 0.2213)]
def variantT(n):
    L = "u.a.x"; body = ""
    for i, (kx, ky, w) in enumerate(TAPS[:n]):
        body += f"vec4 s{i} = textureLod(t, vec2(u.a.y * {kx} + v0.x, u.a.z * {ky} + v0.y), {L}); "
    expr = f"s0 * {TAPS[0][2]}"
    for i in range(1, n): expr = f"({expr}) + s{i} * {TAPS[i][2]}"
    body += f"o = {expr};"
    co = [(UV[0] + UC[0] * kx, UV[1] + UC[1] * ky) for kx, ky, w in TAPS[:n]]
    for x, y in co: assert 0 < x < 1 and 0 < y < 1 and min(abs(x * 4 - round(x * 4)), abs(y * 4 - round(y * 4))) > 0.08, (x, y)
    exp = [sum(G.tb(sample_word(x, y, 4, 4))[c] * TAPS[i][2] for i, (x, y) in enumerate(co)) for c in range(4)]
    return dict(name=f"tap{n}", frag=HD.replace("vec4 a; vec4 b; vec4 c; vec4 d;", "vec4 a;") + "void main() { " + body + " }\n",
                expect=G.W(exp), exp=exp)
def mainT(out):
    g = paths.glslc(); d0 = f"{out}/run"; guard(d0); shutil.rmtree(d0, ignore_errors=True); os.makedirs(d0 + "/push/tex")
    shutil.copy(f"{out}/captri12v", d0 + "/push/captri")
    for bn in ("vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(os.path.dirname(out), "cap9", "push", bn), d0 + "/push/")
    J = []; P = {}
    for n in (1, 2, 3):
        s = variantT(n); d = f"{d0}/push/tex/{s['name']}"; os.makedirs(d)
        for fn, txt, st in (("tri.vert", G.vert(G.VXY), "vert"), ("tri.frag", s["frag"], "frag")):
            open(f"{d}/{fn}", "w").write(txt)
            r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
            if r.returncode: print("COMPILE FAIL", r.stderr[:400]); return 1
        J.append(f"{s['name']} log {G.G4} format=bgra8 tiling=linear ubo=1 ubomap=1 ubol=0 ubox={UC[0]} uboy={UC[1]} expect=0x{s['expect']:08x} tol=2 dir=tex/{s['name']}")
        P[s["name"]] = f"0x{s['expect']:08x}"; print(s["name"], P[s["name"]], [round(x, 4) for x in s["exp"]])
    open(d0 + "/jobs.txt", "w").write("\n".join(J) + "\n"); pj = json.dumps(P)
    open(d0 + "/predictions.json", "w").write(pj); open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    return 0
# Batch cell1: the one missing cell for an own blur from single-operation groups: a varying and a shared register as the
# two operands of one add whose result is the sample's coordinate temp (no literal, no product): o = textureLod(t,
# v0.xy + U, L) * 1. U chosen so the coordinate stays inside the texel grid away from edges.
UCELL = (0.2371, -0.2617)
def mainCell(out):
    g = paths.glslc(); d0 = f"{out}/run"; guard(d0); shutil.rmtree(d0, ignore_errors=True)
    d = f"{d0}/push/tex/cell1"; os.makedirs(d); shutil.copy(f"{out}/captri12v", d0 + "/push/captri")
    for bn in ("vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(os.path.dirname(out), "cap9", "push", bn), d0 + "/push/")
    frag = HD.replace("vec4 a; vec4 b; vec4 c; vec4 d;", "vec4 a;") + "void main() { o = textureLod(t, v0.xy + vec2(u.a.y, u.a.z), u.a.x); }\n"
    x, y = UV[0] + UCELL[0], UV[1] + UCELL[1]
    assert 0 < x < 1 and 0 < y < 1 and min(abs(x * 4 - round(x * 4)), abs(y * 4 - round(y * 4))) > 0.08, (x, y)
    e = G.W(G.tb(sample_word(x, y, 4, 4)))
    for fn, txt, st in (("tri.vert", G.vert(G.VXY), "vert"), ("tri.frag", frag, "frag")):
        open(f"{d}/{fn}", "w").write(txt)
        r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
        if r.returncode: print("COMPILE FAIL", r.stderr[:400]); return 1
    open(d0 + "/jobs.txt", "w").write(f"cell1 log {G.G4} format=bgra8 tiling=linear ubo=1 ubomap=1 ubol=0 ubox={UCELL[0]} uboy={UCELL[1]} expect=0x{e:08x} tol=2 dir=tex/cell1\n")
    pj = json.dumps(dict(cell1=f"0x{e:08x}")); open(d0 + "/predictions.json", "w").write(pj)
    open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n"); print("cell1 expect", pj); return 0
def main(out):
    g = paths.glslc(); bad = 0
    d0 = f"{out}/run"; guard(d0); shutil.rmtree(d0, ignore_errors=True); os.makedirs(d0 + "/push/tex")
    shutil.copy(f"{out}/captri12v", d0 + "/push/captri")
    for bn in ("vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(os.path.dirname(out), "cap9", "push", bn), d0 + "/push/")
    J = []
    for s in S:
        d = f"{d0}/push/tex/{s['name']}"; os.makedirs(d)
        for fn, txt, st in (("tri.vert", G.vert(G.VXY), "vert"), ("tri.frag", s["frag"], "frag")):
            open(f"{d}/{fn}", "w").write(txt)
            r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
            if r.returncode: print("COMPILE FAIL", s["name"], r.stderr[:400]); bad += 1
        J.append(f"{s['name']} va {G.G4} format=bgra8 ubo=1 ubol=0 ubox={U[0]} uboy={U[1]} expect=0x{s['expect']:08x} tol=2 dir=tex/{s['name']}")
    open(d0 + "/jobs.txt", "w").write("\n".join(J) + "\n")
    pj = json.dumps({s["name"]: dict(expect=f"0x{s['expect']:08x}", k=s["k"], w=s["w"]) for s in S})
    open(d0 + "/predictions.json", "w").write(pj); open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(len(S), "runs; failures", bad); return bad
if __name__ == "__main__":
    sys.exit(1 if (mainCell(sys.argv[1]) if sys.argv[2:] == ["cell"] else mainT(sys.argv[1]) if sys.argv[2:] == ["T"] else mainD(sys.argv[1]) if sys.argv[2:] == ["D"] else mainC(sys.argv[1]) if sys.argv[2:] == ["C"] else main(sys.argv[1])) else 0)
