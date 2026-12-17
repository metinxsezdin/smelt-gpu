"""Batch regs: fragment register numbers (sample destination, ALU source, output-write source), agreed with
a180a67ee73be1ea0 and a8f0e907a6d33f129 (SAMPLE-NOTES 6.3). Vendor driver only (captri12 + vadump_gfx, sh/runcap.py).
c0 BGRA8 (checked in the picture), c1 RGBA16F. Push colour is captri's default (1,0,0,1) but no run reads it.
python3 regs_gen.py SPDIR (needs SPDIR/captri12) -> SPDIR/run (one part; the coordinator dropped the blind part)."""
import hashlib, json, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import sample_gen as G  # noqa: E402
import paths  # noqa: E402
from gentex import sample_word  # noqa: E402
U0, V0 = G.U0, G.V0
TEX = [(1, 2), (3, 0), (0, 0), (2, 3), (0, 3), (3, 3), (1, 0), (2, 1), (0, 1), (3, 2), (1, 3), (2, 0)]
def tx(t): return G.tb(sample_word((t[0] + .5) / 4, (t[1] + .5) / 4, 4, 4))
def smp(i):
    t = TEX[i]; u, v = (t[0] + .5) / 4, (t[1] + .5) / 4
    c = "v0.xy" if i == 0 else "v0.zw" if i == 1 else f"v0.xy * 0.5 + vec2({u - U0 * .5:.6f}, {v - V0 * .5:.6f})"
    return f"vec4 s{i} = textureLod(s, {c}, 0.0); "
T = [tx(t) for t in TEX]
HD = G.HEAD + G.VIN + G.OUT + "layout(location = 1) out vec4 o1;\n"
S = []
def run(name, body, exp, **kw):
    S.append(dict(name=name, frag=HD + "void main() { " + body + " }\n", expect=G.W(exp), **kw))
run("a1_c0", smp(0) + "o = s0; o1 = vec4(0.25);", T[0])
run("a2_c1", smp(0) + "o = vec4(0.25); o1 = s0;", [.25] * 4)
run("a3_swz", smp(0) + "o = s0 * 0.8; o1 = s0.wzyx * 0.8;", [x * .8 for x in T[0]])
run("a4_two", smp(0) + smp(1) + "o = s1; o1 = s0;", T[1])
run("a6_three", smp(0) + smp(1) + smp(2) + "o = s2; o1 = s0 + s1;", T[2])
run("a8_w", smp(0) + "o = s0 * 0.8; o1 = s0 * 0.5;", [x * .8 for x in T[0]])
def live(n):
    w = [(i + 1) / (n * (n + 1) / 2) for i in range(n)]  # sum 1, unequal
    b = "float h = fract(gl_FragCoord.x) * 2.0; " + "".join(smp(i) for i in range(n))
    b += "o = " + " + ".join(f"s{i} * ({w[i]:.6f} * h)" for i in range(n)) + "; o1 = " + " + ".join(f"s{i} * {w[n - 1 - i]:.6f}" for i in range(n)) + ";"
    run(f"L{n}", b, [sum(w[i] * T[i][k] for i in range(n)) for k in range(4)], n=n)
live(4); live(12)
def main(out):
    g = paths.glslc(); bad = 0; assert len(S) <= 8
    d0 = f"{out}/run"; shutil.rmtree(d0, ignore_errors=True); os.makedirs(d0 + "/push/tex")
    shutil.copy(f"{out}/captri12", d0 + "/push/captri")
    for bn in ("vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(os.path.dirname(out), "cap9", "push", bn), d0 + "/push/")
    J = []
    for s in S:
        d = f"{d0}/push/tex/{s['name']}"; os.makedirs(d)
        for fn, txt, st in (("tri.vert", G.vert(G.VXY), "vert"), ("tri.frag", s["frag"], "frag")):
            open(f"{d}/{fn}", "w").write(txt)
            r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
            if r.returncode: print("COMPILE FAIL", s["name"], r.stderr[:300]); bad += 1
        J.append(f"{s['name']} va {G.G4} format=bgra8 natt=2 attfmts=rgba16f expect=0x{s['expect']:08x} tol=2 dir=tex/{s['name']}")
    open(d0 + "/jobs.txt", "w").write("\n".join(J) + "\n")
    json.dump([{k: v for k, v in s.items() if k != "frag"} for s in S], open(d0 + "/spec.json", "w"), indent=0)
    pj = json.dumps({s["name"]: f"0x{s['expect']:08x}" for s in S}); open(d0 + "/predictions.json", "w").write(pj)
    open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(len(S), "runs; failures", bad); return bad
if __name__ == "__main__":
    sys.exit(1 if main(sys.argv[1]) else 0)
