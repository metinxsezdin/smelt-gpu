"""Batch cap20: register fields of the fragment sample group (pvr/SAMPLE-NOTES.md). Offline generator, vendor driver only
(captri9 from SP/cap9/push + vadump_gfx through sh/runcap.py).
python3 sample_gen.py SPDIR   (SPDIR = scratchpad cap20) -> SPDIR/fit and SPDIR/blind (jobs.txt, push/tex/NAME/*.spv,
spec.json, predictions.json + sha256, written before any capture). One change at a time from the base
`o = texture(s, v0.xy)` (v0 a varying that is the same at every vertex, texture 4x4 grad, nearest). captri9 has at most
two textures (tex2): 3 and 4 textures cannot be run with it (SAMPLE-NOTES)."""
import hashlib, json, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.join(HERE, "..", "sh")); sys.path.insert(0, HERE)
from gentex import K, TRI_VERT, word, bytes_, unorm_hd, sample_word, vary_vert  # noqa: E402
import paths  # noqa: E402

G4 = "tex=1 texw=4 texh=4 pattern=grad"
U0, V0 = 0.375, 0.625          # texel (1, 2)
U1, V1 = 0.875, 0.125          # texel (3, 0)
TA, TB = sample_word(U0, V0, 4, 4), sample_word(U1, V1, 4, 4)
KB = bytes_(K); KF = [b / 255 for b in KB]
def tb(w): return [b / 255 for b in bytes_(w)]
def W(f4): return word([unorm_hd(min(max(x, 0.0), 1.0)) for x in f4])
HEAD = "#version 450\nlayout(set = 0, binding = 0) uniform sampler2D s;\n"
HEAD2 = HEAD + "layout(set = 0, binding = 1) uniform sampler2D s2;\n"
PC = "layout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\n"
VIN = "layout(location = 0) in vec4 v0;\n"; VIN1 = "layout(location = 1) in vec4 v1;\n"
OUT = "layout(location = 0) out vec4 o;\n"
def vert(e0, e1=None):
    v = vary_vert(e0)
    if e1: v = v.replace("layout(location = 0) out vec4 v0;", "layout(location = 0) out vec4 v0;\nlayout(location = 1) out vec4 v1;").replace("  v0 = ", f"  v1 = {e1};\n  v0 = ")
    return v
VXY = f"vec4({U0}, {V0}, {U1}, {V1})"
S = []
def run(name, body, expect, decl=HEAD + VIN, vx=VXY, v1=None, args=G4, blind=False, **kw):
    fr = decl + (VIN1 if v1 else "") + OUT + "void main() { %s }\n" % body
    S.append(dict(name=name, frag=fr, vert=vert(vx, v1), args=args, expect=expect, blind=blind, **kw))

# 1. coordinate source (one change each from c_var)
run("c_var", "o = texture(s, v0.xy);", TA, form="vary")
run("c_var_zw", "o = texture(s, v0.zw);", TB, form="vary")
run("c_var_yx", "o = texture(s, v0.yx);", TA, vx=f"vec4({V0}, {U0}, {U1}, {V1})", form="vary")
run("c_var1", "o = texture(s, v1.xy);", TB, v1=f"vec4({U1}, {V1}, 0.0, 0.0)", form="vary")
run("c_tmp", "o = texture(s, v0.xy * 0.5 + 0.25);", TA, vx=f"vec4({(U0 - .25) * 2}, {(V0 - .25) * 2}, {U1}, {V1})", form="regs")
run("c_tmp2", "o = texture(s, v0.xy + v0.zw);", TA, vx=f"vec4(0.25, 0.5, {U0 - .25}, {V0 - .5})", form="regs")
run("c_uni", "o = texture(s, p.c.xy);", sample_word(KF[0], KF[1], 4, 4), decl=HEAD + PC + VIN, form="regs")
run("c_const", f"o = texture(s, vec2({U0}, {V0}));", TA, form="regs")
run("c_fc", "o = texture(s, gl_FragCoord.xy / 32.0);", None, args=G4 + " check=tex", form="fc")
# 2. channels / result registers
z = lambda f: f
ta = tb(TA)
run("ch_r", "o = vec4(texture(s, v0.xy).r, 0.0, 0.0, 1.0);", W([ta[0], 0, 0, 1]), ch="r")
run("ch_g", "o = vec4(texture(s, v0.xy).g, 0.0, 0.0, 1.0);", W([ta[1], 0, 0, 1]), ch="g")
run("ch_a", "o = vec4(texture(s, v0.xy).a, 0.0, 0.0, 1.0);", W([ta[3], 0, 0, 1]), ch="a")
run("ch_rg", "o = vec4(texture(s, v0.xy).rg, 0.0, 1.0);", W([ta[0], ta[1], 0, 1]), ch="rg")
run("ch_ba", "o = vec4(texture(s, v0.xy).ba, 0.0, 1.0);", W([ta[2], ta[3], 0, 1]), ch="ba")
run("ch_rgb", "o = vec4(texture(s, v0.xy).rgb, 1.0);", W([ta[0], ta[1], ta[2], 1]), ch="rgb")
run("ch_wzyx", "o = texture(s, v0.xy).wzyx;", W(ta[::-1]), ch="wzyx")
run("ch_mid", "o = vec4(0.0, texture(s, v0.xy).rg, 1.0);", W([0, ta[0], ta[1], 1]), ch="rg@1")
# 3. two samples / two textures (captri9 tex2: 1 own sampler, 2 shared sampler; second texture solid texcol2)
T2C = 0xff20c040; t2 = tb(T2C); tbb = tb(TB)
run("two_add", "o = texture(s, v0.xy) * 0.5 + texture(s, v0.zw) * 0.5;", W([(a + b) / 2 for a, b in zip(ta, tbb)]), tol=2, n=2)
run("two_mix", "o = mix(texture(s, v0.xy), texture(s, v0.zw), 0.25);", W([a + (b - a) * .25 for a, b in zip(ta, tbb)]), tol=2, n=2)
run("t2_sep", "o = texture(s, v0.xy) * 0.5 + texture(s2, v0.zw) * 0.5;", W([(a + b) / 2 for a, b in zip(ta, t2)]), decl=HEAD2 + VIN, args=G4 + " tex2=1", tol=2, n=2)
run("t2_shared", "o = texture(s, v0.xy) * 0.5 + texture(s2, v0.zw) * 0.5;", W([(a + b) / 2 for a, b in zip(ta, t2)]), decl=HEAD2 + VIN, args=G4 + " tex2=2", tol=2, n=2)
run("t2_only2", "o = texture(s2, v0.xy);", T2C, decl=HEAD2 + VIN, args=G4 + " tex2=1", n=1)
run("t2_rev", "o = texture(s2, v0.zw) * 0.5 + texture(s, v0.xy) * 0.5;", W([(a + b) / 2 for a, b in zip(ta, t2)]), decl=HEAD2 + VIN, args=G4 + " tex2=1", tol=2, n=2)
# 4. ops on the result, saturate
run("mul_var", "o = texture(s, v0.xy) * v1;", W([a * .5 for a in ta]), v1="vec4(0.5)", tol=2, op="mulv")
run("mul_uni", "o = texture(s, v0.xy) * p.c;", W([a * k for a, k in zip(ta, KF)]), decl=HEAD + PC + VIN, tol=2, op="mulu")
run("sat_tex", "o = clamp(texture(s, v0.xy) * 2.0, 0.0, 1.0);", W([a * 2 for a in ta]), tol=2, op="sat")
run("sat_var", "o = clamp(v0 * 4.0 - 1.0, 0.0, 1.0);", W([U0 * 4 - 1, V0 * 4 - 1, U1 * 4 - 1, V1 * 4 - 1]), tol=2, op="sat")
run("sat_uni", "o = clamp(p.c * 2.0, 0.0, 1.0);", W([k * 2 for k in KF]), decl=HEAD + PC + VIN, tol=2, op="sat")
run("sat_mul", "o = clamp(texture(s, v0.xy) * p.c * 4.0, 0.0, 1.0);", W([a * k * 4 for a, k in zip(ta, KF)]), decl=HEAD + PC + VIN, tol=2, op="sat")
# 5. bias / lod / offset (iOS #1, #4, #9, #15 use bias + offset)
run("bias", "o = texture(s, v0.xy, 0.5);", TA, form="bias")
run("lod", "o = textureLod(s, v0.xy, 0.0);", TA, form="lod")
run("off", "o = textureOffset(s, v0.xy, ivec2(1, 0));", sample_word(U0 + .25, V0, 4, 4), form="off")
run("off2", "o = textureOffset(s, v0.xy, ivec2(-1, 1));", sample_word(U0 - .25, V0 + .25, 4, 4), form="off")
run("bias_off", "o = textureOffset(s, v0.xy, ivec2(1, 0), 0.5);", sample_word(U0 + .25, V0, 4, 4), form="biasoff")
run("c_tmp_zw", "o = texture(s, v0.zw * 0.5 + 0.25);", TA, vx=f"vec4({U1}, {V1}, {(U0 - .25) * 2}, {(V0 - .25) * 2})", form="regs")
# 6. BLIND (two of the changes above combined; scored once after freeze)
B = dict(blind=True)
run("B_zw_rg", "o = vec4(texture(s, v0.zw).rg, 0.0, 1.0);", W([tbb[0], tbb[1], 0, 1]), ch="rg", **B)
run("B_uni_r", "o = vec4(texture(s, p.c.xy).r, 0.0, 0.0, 1.0);", W([tb(sample_word(KF[0], KF[1], 4, 4))[0], 0, 0, 1]), decl=HEAD + PC + VIN, ch="r", **B)
run("B_tmp_mulu", "o = texture(s, v0.xy * 0.5 + 0.25) * p.c;", W([a * k for a, k in zip(ta, KF)]), decl=HEAD + PC + VIN, vx=f"vec4({(U0 - .25) * 2}, {(V0 - .25) * 2}, {U1}, {V1})", tol=2, **B)
run("B_t2_b", "o = vec4(texture(s2, v0.xy).b, 0.0, 0.0, 1.0);", W([t2[2], 0, 0, 1]), decl=HEAD2 + VIN, args=G4 + " tex2=1", ch="b", **B)
run("B_bias_tmp", "o = texture(s, v0.xy * 0.5 + 0.25, 0.5);", TA, vx=f"vec4({(U0 - .25) * 2}, {(V0 - .25) * 2}, {U1}, {V1})", **B)
run("B_off_zw", "o = textureOffset(s, v0.zw, ivec2(-1, 1));", sample_word(U1 - .25, V1 + .25, 4, 4), **B)
run("B_sat_yx", "o = clamp(texture(s, v0.yx) * 2.0, 0.0, 1.0);", W([a * 2 for a in ta]), vx=f"vec4({V0}, {U0}, {U1}, {V1})", tol=2, **B)
run("B_mix_rev", "o = mix(texture(s, v0.zw), texture(s, v0.xy), 0.25);", W([b + (a - b) * .25 for a, b in zip(ta, tbb)]), tol=2, **B)
run("B_lod_ba", "o = vec4(textureLod(s, v0.xy, 0.0).ba, 0.0, 1.0);", W([ta[2], ta[3], 0, 1]), **B)
run("B_fc_rgb", "o = vec4(texture(s, gl_FragCoord.xy / 32.0).rgb, 1.0);", None, args=G4 + " check=tex", **B)
run("B_mulv_g", "o = vec4(texture(s, v0.xy).g * v1.x, 0.0, 0.0, 1.0);", W([ta[1] * .5, 0, 0, 1]), v1="vec4(0.5)", tol=2, **B)
run("B_t2s_mulu", "o = (texture(s, v0.xy) * 0.5 + texture(s2, v0.zw) * 0.5) * p.c;", W([(a + b) / 2 * k for a, b, k in zip(ta, t2, KF)]), decl=HEAD2 + PC + VIN, args=G4 + " tex2=2", tol=3, **B)
run("B_var1_a", "o = vec4(texture(s, v1.xy).a, 0.0, 0.0, 1.0);", W([tbb[3], 0, 0, 1]), v1=f"vec4({U1}, {V1}, 0.0, 0.0)", **B)
run("B_tmp2_off", "o = textureOffset(s, v0.xy + v0.zw, ivec2(1, 0));", sample_word(U0 + .25, V0, 4, 4), vx=f"vec4(0.25, 0.5, {U0 - .25}, {V0 - .5})", **B)
run("B_satmul_v", "o = clamp(texture(s, v0.xy) * v1 * 4.0, 0.0, 1.0);", W([a * .5 * 4 for a in ta]), v1="vec4(0.5)", tol=2, **B)
run("B_mid_ba", "o = vec4(0.0, texture(s, v0.xy).ba, 1.0);", W([0, ta[2], ta[3], 1]), **B)

PRED = ("1-word sample group iff the coordinate comes straight from a varying or gl_FragCoord; 2 words for register "
        "coordinates; 3 words iff textureOffset (word 3 800c8100); word 1 bit 15 on the second sample; word 1 bits 0-3 = 8, "
        "16-30 = 0x4240; channel words as TEXTURE-NOTES 13.5/13.6 (r 1010503e, rg 1010703e, rgba 3010703e) [rules of sampdec.py]")
def main(out):
    g = paths.glslc(); bad = 0
    assert len(S) <= 70 and sum(s["blind"] for s in S) >= 15, (len(S), sum(s["blind"] for s in S))
    src = os.path.join(os.path.dirname(out), "cap9", "push")
    for sub in ("fit", "blind"):
        d0 = f"{out}/{sub}"; shutil.rmtree(d0, ignore_errors=True); os.makedirs(d0 + "/push/tex")
        for b in ("captri", "vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(src, b), d0 + "/push/")
        SS = [s for s in S if s["blind"] == (sub == "blind")]; J = []
        for s in SS:
            d = f"{d0}/push/tex/{s['name']}"; os.makedirs(d)
            for fn, txt, st in (("tri.vert", s["vert"], "vert"), ("tri.frag", s["frag"], "frag")):
                open(f"{d}/{fn}", "w").write(txt)
                r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
                if r.returncode: print("COMPILE FAIL", s["name"], r.stderr); bad += 1
            e = "" if s["expect"] is None else f" expect=0x{s['expect']:08x}"
            J.append(f"{s['name']} va {s['args']}{e} tol={s.get('tol', 0)} dir=tex/{s['name']}")
        open(d0 + "/jobs.txt", "w").write("\n".join(J) + "\n")
        json.dump([{k: v for k, v in s.items() if k not in ("frag", "vert")} for s in SS], open(d0 + "/spec.json", "w"), indent=0)
        pj = json.dumps({"rule": PRED, "runs": [s["name"] for s in SS]}, indent=0); open(d0 + "/predictions.json", "w").write(pj)
        open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(f"{len(S)} runs, {sum(s['blind'] for s in S)} blind, failures {bad}"); return bad
if __name__ == "__main__":
    sys.exit(1 if main(sys.argv[1]) else 0)
