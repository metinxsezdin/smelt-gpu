"""Batch chain (4 runs): o = last of 3 / 4 samples written straight out (a180a67ee73be1ea0), and dependent chains of
3 and 6 samples (coordinate i+1 = texel centre + 0.05 * s_i.xy, stays inside the texel) with a running sum
(SAMPLE-NOTES 6.4). c0 BGRA8 checked, c1 RGBA16F = 0.25. Push colour not read. Vendor driver only, captri12."""
import hashlib, json, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import sample_gen as G  # noqa: E402
import paths  # noqa: E402
import regs_gen as R  # noqa: E402
HD = R.HD; T = R.T; TEX = R.TEX
S = []
def run(name, body, exp): S.append(dict(name=name, frag=HD + "void main() { " + body + " }\n", expect=G.W(exp)))
run("last3", "".join(R.smp(i) for i in range(3)) + "o = s2; o1 = vec4(0.25);", T[2])
run("last4", "".join(R.smp(i) for i in range(4)) + "o = s3; o1 = vec4(0.25);", T[3])
def chain(n):
    w = [(i + 1) / (n * (n + 1) / 2) for i in range(n)]
    b = R.smp(0) + f"vec4 sum = s0 * {w[0]:.6f}; "
    for i in range(1, n):
        u, v = ((TEX[i][0] + .5) / 4, (TEX[i][1] + .5) / 4)
        b += f"vec4 s{i} = textureLod(s, vec2({u:.6f}, {v:.6f}) + s{i - 1}.xy * 0.05, 0.0); sum = s{i} * {w[i]:.6f} + sum; "
    run(f"chain{n}", b + "o = sum; o1 = vec4(0.25);", [sum(w[i] * T[i][k] for i in range(n)) for k in range(4)])
chain(3); chain(6)
def chainu(n):  # batch chain2: dependency factor from the push constant p.c.y (captri default push (1,0,0,1): 0)
    w = [(i + 1) / (n * (n + 1) / 2) for i in range(n)]
    b = R.smp(0) + f"vec4 sum = s0 * {w[0]:.6f}; "
    for i in range(1, n):
        u, v = ((TEX[i % len(TEX)][0] + .5) / 4, (TEX[i % len(TEX)][1] + .5) / 4)
        b += f"vec4 s{i} = textureLod(s, vec2({u:.6f}, {v:.6f}) + s{i - 1}.xy * p.c.y, 0.0); sum = s{i} * {w[i]:.6f} + sum; "
    S2.append(dict(name=f"chainu{n}", frag=G.HEAD + G.PC + G.VIN + G.OUT + "void main() { " + b + "o = sum; }\n",
                   expect=G.W([sum(w[i] * T[i % len(TEX)][k] for i in range(n)) for k in range(4)])))
S2 = []; chainu(6); chainu(13)
if os.environ.get("CHAIN2"): S = S2
def chaind(n):  # batch chain3: 13 distinct offsets (no hardware-constant values) and 13 distinct weights
    from gentex import sample_word
    us = [0.03 + 0.0712 * i for i in range(n)]; vs = [0.97 - 0.0693 * i for i in range(n)]
    off = [(round(u, 4), round(v, 4)) for u, v in zip(us, vs)]
    w = [round(0.02 + 0.0089 * i, 4) for i in range(n)]
    tf = [G.tb(sample_word(u, v, 4, 4)) for u, v in off]
    b = G.HEAD + G.PC + G.VIN + G.OUT + "void main() { vec4 s0 = textureLod(s, v0.xy, 0.0); " + f"vec4 sum = s0 * {w[0]}; "
    for i in range(1, n):
        b += f"vec4 s{i} = textureLod(s, vec2({off[i][0]}, {off[i][1]}) + s{i - 1}.xy * p.c.y, 0.0); sum = s{i} * {w[i]} + sum; "
    t0 = R.T[0]
    S3.append(dict(name=f"chaind{n}", frag=b + "o = sum; }\n", off=off, w=w,
                   expect=G.W([w[0] * t0[k] + sum(w[i] * tf[i][k] for i in range(1, n)) for k in range(4)])))
S3 = []; chaind(13)
if os.environ.get("CHAIN3"): S = S3
def main(out):
    g = paths.glslc(); bad = 0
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
        J.append(f"{s['name']} va {G.G4} format=bgra8{"" if os.environ.get("CHAIN2") or os.environ.get("CHAIN3") else " natt=2 attfmts=rgba16f"} expect=0x{s['expect']:08x} tol=2 dir=tex/{s['name']}")
    open(d0 + "/jobs.txt", "w").write("\n".join(J) + "\n")
    pj = json.dumps({s["name"]: dict(expect=f"0x{s['expect']:08x}", off=s.get("off"), w=s.get("w")) for s in S}); open(d0 + "/predictions.json", "w").write(pj)
    open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(len(S), "runs; failures", bad); return bad
if __name__ == "__main__":
    sys.exit(1 if main(sys.argv[1]) else 0)
