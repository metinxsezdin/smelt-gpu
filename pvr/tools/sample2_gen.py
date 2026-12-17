"""Batch cap23: canonical sample forms for the compiler (pvr/SAMPLE-NOTES.md 4). Offline generator, vendor driver only.
python3 sample2_gen.py SPDIR   (SPDIR = scratchpad cap23; SPDIR/build/captri = pvr/captri10.c built with the NDK)
-> SPDIR/fit, SPDIR/blind (jobs.txt, push/tex/NAME/*.spv, spec.json, predictions.json + sha256, before any capture).
Canonical form: always a full rgba sample of a 4x4 grad texture (nearest, one level), v0 = varying coordinate,
v1 = (0.5, 0.5, 0.5, 0.5) varying, p.c = push colour (uniform). iOS (IOS-SHADER-NEEDS census): sample + offset flag
(offset always (0,0) in the recording: 163 of 163 functions) + LOD bias, coordinate from a varying = 33.9 % of binds;
explicit LOD with a computed / varying coordinate 5.0 / 4.2 %."""
import hashlib, json, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import sample_gen as G  # noqa: E402  (helpers only; its list is not used)
import paths  # noqa: E402

TA = G.TA; ta = G.tb(TA); KF = G.KF; T2 = 0xff20c040; t2 = G.tb(T2)
H4 = G.HEAD + "".join(f"layout(set = 0, binding = {k}) uniform sampler2D s{k};\n" for k in (1, 2, 3))
VT = f"vec4({(G.U0 - .25) * 2}, {(G.V0 - .25) * 2}, {G.U1}, {G.V1})"      # v0.xy*0.5+0.25 = (U0, V0)
S = []
def run(name, body, expect, decl=G.HEAD + G.PC + G.VIN, vx=G.VXY, args=G.G4, tol=0, blind=False, **kw):
    fr = decl + G.VIN1 + G.OUT + "void main() { %s }\n" % body
    S.append(dict(name=name, frag=fr, vert=G.vert(vx, "vec4(0.5)"), args=args, expect=expect, tol=tol, blind=blind, **kw))
W = G.W
# 1. LOD bias / level sources, zero offset, computed coordinates (one change each from b_u)
run("b_u", "o = texture(s, v0.xy, p.c.x);", TA, form="bias")
run("b_v", "o = texture(s, v0.xy, v1.x);", TA, form="bias")
run("b_k", "o = texture(s, v0.xy, 0.5);", TA, form="bias")
run("b_none", "o = texture(s, v0.xy);", TA, form="plain")
run("o0", "o = textureOffset(s, v0.xy, ivec2(0, 0));", TA, form="plain?")
run("o0_b_u", "o = textureOffset(s, v0.xy, ivec2(0, 0), p.c.x);", TA, form="bias?")
run("l_u", "o = textureLod(s, v0.xy, p.c.x);", TA, form="lod")
run("l_v", "o = textureLod(s, v0.xy, v1.x);", TA, form="lod")
run("l_k", "o = textureLod(s, v0.xy, 0.0);", TA, form="lod")
run("l_t_u", "o = textureLod(s, v0.xy * 0.5 + 0.25, p.c.x);", TA, vx=VT, form="lod tmp")
run("l_t_k", "o = textureLod(s, v0.xy * 0.5 + 0.25, 0.0);", TA, vx=VT, form="lod tmp")
run("b_t_u", "o = texture(s, v0.xy * 0.5 + 0.25, p.c.x);", TA, vx=VT, form="bias tmp")
run("lo0_k", "o = textureLodOffset(s, v0.xy, 0.0, ivec2(0, 0));", TA, form="lod?")
# 2. the result: times a varying, a uniform, a literal (output groups after the canonical sample)
run("b_u_mv", "o = texture(s, v0.xy, p.c.x) * v1;", W([a * .5 for a in ta]), tol=2, op="mulv")
run("b_u_mu", "o = texture(s, v0.xy, p.c.x) * p.c;", W([a * k for a, k in zip(ta, KF)]), tol=2, op="mulu")
run("b_u_mk", "o = texture(s, v0.xy, p.c.x) * 0.5;", W([a * .5 for a in ta]), tol=2, op="mulk")
run("l_k_mv", "o = textureLod(s, v0.xy, 0.0) * v1;", W([a * .5 for a in ta]), tol=2, op="mulv")
# 3. 1-4 textures (captri10 ntex; textures 1.. solid T2), LOD 0, average
def avg(n): return W([(a + (n - 1) * b) / n for a, b in zip(ta, t2)])
run("t2", "o = (textureLod(s, v0.xy, 0.0) + textureLod(s1, v0.xy, 0.0)) * 0.5;", avg(2), decl=H4 + G.PC + G.VIN, args=G.G4 + " tex2=1 ntex=4", tol=2, ntex=2)
run("t3", "o = (textureLod(s, v0.xy, 0.0) + textureLod(s1, v0.xy, 0.0) + textureLod(s2, v0.xy, 0.0)) * (1.0 / 3.0);", avg(3), decl=H4 + G.PC + G.VIN, args=G.G4 + " tex2=1 ntex=4", tol=2, ntex=3)
run("t4", "o = (textureLod(s, v0.xy, 0.0) + textureLod(s1, v0.xy, 0.0) + textureLod(s2, v0.xy, 0.0) + textureLod(s3, v0.xy, 0.0)) * 0.25;", avg(4), decl=H4 + G.PC + G.VIN, args=G.G4 + " tex2=1 ntex=4", tol=2, ntex=4)
run("t4_sh", "o = (textureLod(s, v0.xy, 0.0) + textureLod(s1, v0.xy, 0.0) + textureLod(s2, v0.xy, 0.0) + textureLod(s3, v0.xy, 0.0)) * 0.25;", avg(4), decl=H4 + G.PC + G.VIN, args=G.G4 + " tex2=2 ntex=4", tol=2, ntex=4)
run("t_only3", "o = textureLod(s3, v0.xy, 0.0);", T2, decl=H4 + G.PC + G.VIN, args=G.G4 + " tex2=1 ntex=4", ntex=1)
run("t_only2", "o = textureLod(s2, v0.xy, 0.0);", T2, decl=H4 + G.PC + G.VIN, args=G.G4 + " tex2=1 ntex=4", ntex=1)
# 4. BLIND (two fit changes combined)
B = dict(blind=True)
run("B_b_v_mu", "o = texture(s, v0.xy, v1.x) * p.c;", W([a * k for a, k in zip(ta, KF)]), tol=2, **B)
run("B_o0_l_u", "o = textureLodOffset(s, v0.xy, p.c.x, ivec2(0, 0));", TA, **B)
run("B_l_v_mv", "o = textureLod(s, v0.xy, v1.x) * v1;", W([a * .5 for a in ta]), tol=2, **B)
run("B_t3_sh", "o = (textureLod(s, v0.xy, 0.0) + textureLod(s1, v0.xy, 0.0) + textureLod(s2, v0.xy, 0.0)) * (1.0 / 3.0);", avg(3), decl=H4 + G.PC + G.VIN, args=G.G4 + " tex2=2 ntex=4", tol=2, **B)
run("B_l_t_v", "o = textureLod(s, v0.xy * 0.5 + 0.25, v1.x);", TA, vx=VT, **B)
run("B_o0_b_v", "o = textureOffset(s, v0.xy, ivec2(0, 0), v1.x);", TA, **B)
run("B_t4_mu", "o = (textureLod(s, v0.xy, 0.0) + textureLod(s1, v0.xy, 0.0) + textureLod(s2, v0.xy, 0.0) + textureLod(s3, v0.xy, 0.0)) * 0.25 * p.c;", W([(a + 3 * b) / 4 * k for a, b, k in zip(ta, t2, KF)]), decl=H4 + G.PC + G.VIN, args=G.G4 + " tex2=1 ntex=4", tol=3, **B)
run("B_b_k_mv", "o = texture(s, v0.xy, 0.5) * v1;", W([a * .5 for a in ta]), tol=2, **B)
run("B_t_only1", "o = textureLod(s1, v0.xy, 0.0);", T2, decl=H4 + G.PC + G.VIN, args=G.G4 + " tex2=1 ntex=4", **B)
run("B_b_t_v", "o = texture(s, v0.xy * 0.5 + 0.25, v1.x);", TA, vx=VT, **B)
PRED = ("[guess, before capture] bias from a uniform/varying = the cap20 bias form `3008303e c0400808` (bias value outside the "
        "group); zero offset = the plain form (no third word); lod = `3008303e c2400808` whatever its source; a computed "
        "coordinate clears word 0 bit 28 and sets bit 15 (cap20 post hoc); texture k of n: word 0 bits 11/14 pattern extends "
        "(k = 1 seen); multiplies by varying/uniform/literal follow as separate output groups")
def main(out):
    g = paths.glslc(); bad = 0
    assert len(S) <= 40 and sum(s["blind"] for s in S) >= 8
    for sub in ("fit", "blind"):
        d0 = f"{out}/{sub}"; shutil.rmtree(d0, ignore_errors=True); os.makedirs(d0 + "/push/tex")
        shutil.copy(f"{out}/build/captri", d0 + "/push/")
        for b in ("vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(os.path.dirname(out), "cap9", "push", b), d0 + "/push/")
        SS = [s for s in S if s["blind"] == (sub == "blind")]; J = []
        for s in SS:
            d = f"{d0}/push/tex/{s['name']}"; os.makedirs(d)
            for fn, txt, st in (("tri.vert", s["vert"], "vert"), ("tri.frag", s["frag"], "frag")):
                open(f"{d}/{fn}", "w").write(txt)
                r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
                if r.returncode: print("COMPILE FAIL", s["name"], r.stderr); bad += 1
            J.append(f"{s['name']} va {s['args']} expect=0x{s['expect']:08x} tol={s['tol']} dir=tex/{s['name']}")
        open(d0 + "/jobs.txt", "w").write("\n".join(J) + "\n")
        json.dump([{k: v for k, v in s.items() if k not in ("frag", "vert")} for s in SS], open(d0 + "/spec.json", "w"), indent=0)
        pj = json.dumps({"rule": PRED, "runs": [s["name"] for s in SS]}, indent=0); open(d0 + "/predictions.json", "w").write(pj)
        open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(f"{len(S)} runs, {sum(s['blind'] for s in S)} blind, failures {bad}"); return bad
if __name__ == "__main__":
    sys.exit(1 if main(sys.argv[1]) else 0)
