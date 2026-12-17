"""Batch pairs: one-change pairs around the sample result (SAMPLE-NOTES 6.2). Our own shaders, vendor driver only
(captri12 + vadump_gfx via sh/runcap.py). python3 pair_gen.py SPDIR (needs SPDIR/captri12) -> fit, blind; the
predictions of the three wait explanations are written and hashed here before any capture.
Texture 4x4 grad, nearest; v0 = (0.375, 0.625, 0.875, 0.125) constant varying; s0 = texel (1,2) straight from v0.xy,
s1 = texel (3,0) at v0.zw (also straight), p.c = push colour. One colour per picture."""
import hashlib, json, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import sample_gen as G  # noqa: E402
import paths  # noqa: E402
a = G.tb(G.TA); b = G.tb(G.TB); k = G.KF; v = [G.U0, G.V0, G.U1, G.V1]
HD = G.HEAD + G.PC + G.VIN + G.OUT
S0 = "vec4 s0 = textureLod(s, v0.xy, 0.0); "; S1 = "vec4 s1 = textureLod(s, v0.zw, 0.0); "
def chain(n): return "float t = p.c.y; " + "".join("t = t * 1.25 + 0.0625; " for _ in range(n))
def tval(n):
    t = k[1]
    for _ in range(n): t = t * 1.25 + .0625
    return t
S = []
def run(name, body, exp, kind, blind=False):
    S.append(dict(name=name, frag=HD + "void main() { " + body + " }\n", expect=G.W(exp), blind=blind, kind=kind))
# 1. register
run("r_a", S0 + S1 + "o = vec4(s0.x, s0.y, s1.z, s1.w);", [a[0], a[1], b[2], b[3]], "reg")
run("r_b", S0 + S1 + "o = vec4(s1.x, s1.y, s0.z, s0.w);", [b[0], b[1], a[2], a[3]], "reg")
run("r_sum", S0 + S1 + "o = s0 * 0.25 + s1 * 0.5;", [x * .25 + y * .5 for x, y in zip(a, b)], "reg")
run("r_sum_sw", S1 + S0 + "o = s0 * 0.25 + s1 * 0.5;", [x * .25 + y * .5 for x, y in zip(a, b)], "reg")
run("r_live", "float h = fract(gl_FragCoord.x) * p.c.x; " + S0 + S1 + "o = s0 * 0.25 + s1 * 0.5 + h;", [x * .25 + y * .5 + .5 * k[0] for x, y in zip(a, b)], "reg")
for i, ch in enumerate("xyzw"):
    e = list(k); e[i] = a[i] * .5
    run(f"r_{ch}", S0 + "vec4 c = p.c; c." + ch + f" = s0.{ch} * 0.5; o = c;", e, "reg", blind=ch == "z")
# 2. wait distance
for n in (0, 1, 2, 4, 8):
    run(f"w{n}", S0 + chain(n) + "o = s0 * 0.5 + vec4(t * 0.25);", [x * .5 + tval(n) * .25 for x in a], "wait", blind=n == 4)
run("w_twice", S0 + "float e = s0.x * 0.5; " + chain(4) + "o = vec4(e, s0.x * 0.25 + t * 0.125, p.c.z, p.c.w);",
    [a[0] * .5, a[0] * .25 + tval(4) * .125, k[2], k[3]], "wait")
run("w_order", S0 + S1 + "o = vec4(s1.x * 0.5, s1.y * 0.5 + s0.y * 0.25, s0.z * 0.5, s0.w * 0.5);", [b[0] * .5, b[1] * .5 + a[1] * .25, a[2] * .5, a[3] * .5], "wait", blind=True)
# 3. ALU control: the w0 consumer with a varying / a uniform in place of the sample
run("c_var", "vec4 s0 = v0; " + chain(0) + "o = s0 * 0.5 + vec4(t * 0.25);", [x * .5 + tval(0) * .25 for x in v], "ctl")
run("c_uni", "vec4 s0 = p.c; " + chain(0) + "o = s0 * 0.5 + vec4(t * 0.25);", [x * .5 + tval(0) * .25 for x in k], "ctl", blind=True)
PRED = {
 "interlock": "hardware waits on the register: sample and consumer words identical in w0..w8 except register fields; c_var/c_uni consumer = w0 consumer bit for bit apart from the source field",
 "sample_bit": "a wait/count bit in the sample group: the sample group words differ between w0 and w8 (distance) or in w_order (first reader); consumer unchanged",
 "consumer_bit": "a wait bit in the first reader: the first group reading s0 differs from c_var/c_uni's consumer in a non-source bit, the same in w0..w8; in w_twice only the early reader has it",
 "register": "r_a/r_b: the source fields of the move groups swap between the two results; r_sum vs r_sum_sw: result fields of the two sample groups swap; r_live: all result fields shift by the same amount; r_x..r_w: one consumer, its source field steps by channel"}
def main(out):
    g = paths.glslc(); bad = 0
    assert len(S) <= 20 and sum(s["blind"] for s in S) >= 4
    for sub in ("fit", "blind"):
        d0 = f"{out}/{sub}"; shutil.rmtree(d0, ignore_errors=True); os.makedirs(d0 + "/push/tex")
        shutil.copy(f"{out}/captri12", d0 + "/push/captri")
        for bn in ("vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(os.path.dirname(out), "cap9", "push", bn), d0 + "/push/")
        SS = [s for s in S if s["blind"] == (sub == "blind")]; J = []
        for s in SS:
            d = f"{d0}/push/tex/{s['name']}"; os.makedirs(d)
            for fn, txt, st in (("tri.vert", G.vert(G.VXY), "vert"), ("tri.frag", s["frag"], "frag")):
                open(f"{d}/{fn}", "w").write(txt)
                r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
                if r.returncode: print("COMPILE FAIL", s["name"], r.stderr[:300]); bad += 1
            J.append(f"{s['name']} va {G.G4} expect=0x{s['expect']:08x} tol=2 dir=tex/{s['name']}")
        open(d0 + "/jobs.txt", "w").write("\n".join(J) + "\n")
        json.dump([{kk: vv for kk, vv in s.items() if kk != "frag"} for s in SS], open(d0 + "/spec.json", "w"), indent=0)
        pj = json.dumps(dict(pred=PRED, expect={s["name"]: f"0x{s['expect']:08x}" for s in SS}), indent=0)
        open(d0 + "/predictions.json", "w").write(pj); open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(f"{len(S)} runs, {sum(s['blind'] for s in S)} blind; failures {bad}"); return bad
if __name__ == "__main__":
    sys.exit(1 if main(sys.argv[1]) else 0)
