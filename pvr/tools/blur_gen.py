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
def main(out):
    g = paths.glslc(); bad = 0
    d0 = f"{out}/run"; shutil.rmtree(d0, ignore_errors=True); os.makedirs(d0 + "/push/tex")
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
    sys.exit(1 if main(sys.argv[1]) else 0)
