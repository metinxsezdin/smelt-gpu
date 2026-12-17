"""Batch lod13: our own fragment shaped like iOS pipeline 020335d65f (written here, not from Apple's text): 1-13
explicit-LOD samples of one texture, all but one at computed coordinates, weighted sum, two outputs (BGRA8 attachment 0,
RGBA16F attachment 1). Vendor driver only (captri12 + vadump_gfx via sh/runcap.py).
python3 lod13_gen.py SPDIR (needs SPDIR/captri12) -> SPDIR/fit, SPDIR/blind; predictions + sha256 before any capture.
Texture: 4x4 grad, nearest, one level. v0 = (0.375, 0.625, 0.875, 0.125) varying (constant over the triangle), so every
pixel samples the same texels and the picture is one colour. Sample i: coordinate v0.xy*0.5 + b_i hitting texel T_i;
weights unequal (swapped samples change the colour). Output 1 = same samples, weights reversed."""
import hashlib, json, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import sample_gen as G  # noqa: E402
import paths  # noqa: E402
from gentex import sample_word  # noqa: E402

U0, V0 = G.U0, G.V0
TEX = [(1, 2), (3, 0), (0, 0), (2, 3), (0, 3), (3, 3), (1, 0), (2, 1), (0, 1), (3, 2), (1, 3), (2, 0), (1, 1), (3, 1), (2, 2), (0, 2)]
def coord(t): return ((t[0] + .5) / 4, (t[1] + .5) / 4)
def texf(t): u, v = coord(t); return G.tb(sample_word(u, v, 4, 4))
S = []
def run(name, n, straight=True, order=None, wseed=0, lod="0.0", blind=False, two=True):
    order = order or list(range(n))
    ws = [(k + 1 + wseed) for k in range(n)]; tot = sum(ws) * 1.25; ws = [w / tot for w in ws]
    lines = []; acc0 = [0.0] * 4; acc1 = [0.0] * 4
    for i, ti in enumerate(order):
        t = TEX[ti]; u, v = coord(t)
        if straight and i == 0: assert t == (1, 2); c = "v0.xy"
        else: c = f"v0.xy * 0.5 + vec2({u - U0 * .5:.6f}, {v - V0 * .5:.6f})"
        lines.append(f"vec4 s{i} = textureLod(s, {c}, {lod});")
        f = texf(t)
        for k in range(4): acc0[k] += ws[i] * f[k]; acc1[k] += ws[n - 1 - i] * f[k]
    o0 = " + ".join(f"s{i} * {ws[i]:.6f}" for i in range(n)); o1 = " + ".join(f"s{i} * {ws[n - 1 - i]:.6f}" for i in range(n))
    out = G.OUT + ("layout(location = 1) out vec4 o1;\n" if two else "")
    body = " ".join(lines) + f" o = {o0};" + (f" o1 = {o1};" if two else "")
    fr = G.HEAD + G.PC + G.VIN + out + "void main() { " + body + " }\n"
    args = G.G4 + " format=bgra8" + (" natt=2 attfmts=rgba16f" if two else "")
    S.append(dict(name=name, frag=fr, vert=G.vert(G.VXY), args=args, expect=G.W(acc0), tol=2, blind=blind, n=n,
                  order=order, straight=straight, lod=lod, two=two, out1=[round(x, 5) for x in acc1]))
run("n1", 1); run("n1c", 1, straight=False, order=[1]); run("n2", 2); run("n2sw", 2, order=[1, 0], straight=False)
run("n4", 4); run("n4w", 4, wseed=3); run("n4u", 4, lod="p.c.x"); run("n13", 13); run("n13one", 13, two=False)
run("n13v", 13, lod="v0.w * 0.0"); run("n8", 8)
run("B_n3", 3, blind=True); run("B_n13r", 13, order=[0] + list(range(12, 0, -1)), blind=True); run("B_n6w", 6, wseed=2, blind=True)
PRED = ("[guess, before capture] each sample = cap20 LOD form; computed coordinates: one coordinate group per sample "
        "(word 0 bit 28 clear, bit 15 set); results consumed by fma chain in sample order; output 1 = a second tile write")
def main(out):
    g = paths.glslc(); bad = 0
    assert len(S) <= 16
    for sub in ("fit", "blind"):
        d0 = f"{out}/{sub}"; shutil.rmtree(d0, ignore_errors=True); os.makedirs(d0 + "/push/tex")
        shutil.copy(f"{out}/captri12", d0 + "/push/captri")
        for b in ("vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(os.path.dirname(out), "cap9", "push", b), d0 + "/push/")
        SS = [s for s in S if s["blind"] == (sub == "blind")]; J = []
        for s in SS:
            d = f"{d0}/push/tex/{s['name']}"; os.makedirs(d)
            for fn, txt, st in (("tri.vert", s["vert"], "vert"), ("tri.frag", s["frag"], "frag")):
                open(f"{d}/{fn}", "w").write(txt)
                r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
                if r.returncode: print("COMPILE FAIL", s["name"], r.stderr[:300]); bad += 1
            J.append(f"{s['name']} va {s['args']} expect=0x{s['expect']:08x} tol={s['tol']} dir=tex/{s['name']}")
        open(d0 + "/jobs.txt", "w").write("\n".join(J) + "\n")
        json.dump([{k: v for k, v in s.items() if k not in ("frag", "vert")} for s in SS], open(d0 + "/spec.json", "w"), indent=0)
        pj = json.dumps(dict(rule=PRED, expect={s["name"]: f"0x{s['expect']:08x}" for s in SS}), indent=0)
        open(d0 + "/predictions.json", "w").write(pj); open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(f"{len(S)} runs, {sum(s['blind'] for s in S)} blind; failures {bad}"); return bad
if __name__ == "__main__":
    sys.exit(1 if main(sys.argv[1]) else 0)
