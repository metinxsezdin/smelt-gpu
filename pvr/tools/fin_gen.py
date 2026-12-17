"""Batch fin: the final group "a * b (+ c) -> output pair 0, half c" before write form 8002006a, with operand classes and
registers that differ between runs (own shaders and values, nothing from a recording). Vendor driver only, captri12v
(ubomap=1: UBO words 0, 1, 2 = ubol, ubox, uboy), log mode, linear target, one 4x4 grad texture, nearest.
  fin_wk  sample * literal + uniform colour      fin_vc  sample * varying colour (the top iOS form)
  fin_a   iOS top shape (a48954cef083cbd35, 13.5 % of binds): bias from a uniform, out = (h * s.a, h * s.a, h * s.a, s.a)
  fin_rgb iOS second shape (4.8 %): bias from a uniform, out = (h * s.rgb, s.a); h = a uniform (one mip level: bias has no effect) (aims at the 3-word form)
python3 fin_gen.py SPDIR   (needs SPDIR/captri12v; refuses to overwrite a run folder that has out/)"""
import hashlib, json, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import sample_gen as G  # noqa: E402
import paths  # noqa: E402
from gentex import sample_word  # noqa: E402
UBO = (0.2113, 0.4371, 0.1789); VC = (0.31, 0.57, 0.73, 0.89); WK, AK, UA, SK, SA = 0.3711, 0.1293, 0.6129, 1.7, -0.9
HD = ("#version 450\nlayout(set = 0, binding = 0) uniform sampler2D t;\nlayout(set = 0, binding = 3) uniform B { vec4 a; } u;\n"
      "layout(location = 0) in vec4 v0;\nlayout(location = 1) in vec4 v1;\n" + G.OUT)
ta = G.tb(sample_word(G.U0, G.V0, 4, 4)); K = list(UBO)
RUNS = [("fin_wk", f"o = texture(t, v0.xy) * {WK} + vec4(u.a.xyz, {AK});", [a * WK + k for a, k in zip(ta, K + [AK])]),
        ("fin_vc", "o = texture(t, v0.xy) * v1;", [a * c for a, c in zip(ta, VC)]),
        ("fin_a", "vec4 s = texture(t, v0.xy, u.a.x); o = vec4(u.a.y * s.aaa, s.a);", [ta[3] * K[1]] * 3 + [ta[3]]),
        ("fin_rgb", "vec4 s = texture(t, v0.xy, u.a.x); o = vec4(u.a.y * s.rgb, s.a);", [a * K[1] for a in ta[:3]] + [ta[3]])]

# Batch fin2 (missing classes, two examples each where possible): sample x literal, alpha move, f16 (mediump) result, and
# the blur's last group a*b+c on every half (two-sample and three-sample weighted sums).
tz = G.tb(sample_word(G.U1, G.V1, 4, 4))
RUNS2 = [("f2_lit", "o = texture(t, v0.xy) * 0.3711;", [a * 0.3711 for a in ta]),
         ("f2_amv", "vec4 s = texture(t, v0.xy); o = vec4(s.rgb * 0.6129, s.a);", [a * 0.6129 for a in ta[:3]] + [ta[3]]),
         ("f2_h16", "mediump vec4 s = texture(t, v0.xy); mediump float h = u.a.y; o = s * h;", [a * UBO[1] for a in ta]),
         ("f2_h16l", "mediump vec4 s = texture(t, v0.zw); o = s * 0.4371;", [a * 0.4371 for a in tz]),
         ("f2_fma2", "o = textureLod(t, v0.xy, 0.0) * 0.4111 + textureLod(t, v0.zw, 0.0) * 0.2903;", [a * 0.4111 + b * 0.2903 for a, b in zip(ta, tz)]),
         ("f2_fma3", "o = textureLod(t, v0.xy, 0.0) * 0.4111 + textureLod(t, v0.zw, 0.0) * 0.2903 + v1 * 0.2213;",
          [a * 0.4111 + b * 0.2903 + c * 0.2213 for a, b, c in zip(ta, tz, VC)])]

# Batch finios: the two top iOS shapes in the real iOS layout: h a HALF uniform in buffer 1 (binding 3) at byte 148, the
# bias a float in buffer 2 (binding 4) at byte 0. captri12w (u1h/u1hoff, ubo2/u2f/u2off, need16). The probe (go.sh)
# checks uniformAndStorageBuffer16BitAccess first and stops the batch cleanly if it is missing. Arithmetic in f32 (h is
# converted once); texture one mip level, so the bias value has no effect on the picture.
import struct as _st
HIOS = 0.7193; HH = _st.unpack('<e', _st.pack('<e', HIOS))[0]
HDIOS = ("#version 450\n#extension GL_EXT_shader_16bit_storage : require\n#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require\n"
         "layout(set = 0, binding = 0) uniform sampler2D t;\nlayout(set = 0, binding = 3) uniform B1 { layout(offset = 148) float16_t h; } u1;\n"
         "layout(set = 0, binding = 4) uniform B2 { float bias; } u2;\nlayout(location = 0) in vec4 v0;\nlayout(location = 1) in vec4 v1;\n" + G.OUT)
RUNSIOS = [("ios_a", "vec4 s = texture(t, v0.xy, u2.bias); float h = float(u1.h); o = vec4(h * s.aaa, s.a);", [ta[3] * HH] * 3 + [ta[3]]),
           ("ios_rgb", "vec4 s = texture(t, v0.xy, u2.bias); float h = float(u1.h); o = vec4(h * s.rgb, s.a);", [a * HH for a in ta[:3]] + [ta[3]])]
# Batch captex2 (2026-12-18): the fin-layout single-sample shapes the census still refuses (bias u.a.x, h u.a.y; fin
# layout = isel's FIN_H_REG / bias slot 13): channel swizzles of the result, the plain result, and the result times a
# varying and the uniform (where the sample result sits when it feeds ALU work with a second varying live).
RUNSX = [("x_bgra", "vec4 s = texture(t, v0.xy, u.a.x); o = vec4(u.a.y * s.abg, s.r);", [ta[3] * K[1], ta[2] * K[1], ta[1] * K[1], ta[0]]),
         ("x_aaaa", "o = texture(t, v0.xy, u.a.x).aaaa;", [ta[3]] * 4),
         ("x_rrr", "vec4 s = texture(t, v0.xy, u.a.x); o = vec4(u.a.y * s.rrr, s.r);", [ta[0] * K[1]] * 3 + [ta[0]]),
         ("x_id", "o = texture(t, v0.xy, u.a.x);", list(ta)),
         ("x_vc", "vec4 s = texture(t, v0.xy, u.a.x); o = vec4(s.rgb * v1.rgb * u.a.y, s.a);", [a * c * K[1] for a, c in zip(ta[:3], VC)] + [ta[3]])]
def main(out, runs=None):
    d0 = f"{out}/run"
    if os.path.isdir(d0 + "/out"): sys.exit(f"{d0}/out exists: refusing to overwrite a captured run")
    shutil.rmtree(d0, ignore_errors=True); os.makedirs(d0 + "/push/tex"); g = paths.glslc()
    shutil.copy(f"{out}/captri12w" if runs is RUNSIOS else f"{out}/captri12v", d0 + "/push/captri")
    for bn in ("vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(os.path.dirname(out), "cap9", "push", bn), d0 + "/push/")
    J, P = [], {}
    for name, body, exp in (runs or RUNS):
        d = f"{d0}/push/tex/{name}"; os.makedirs(d)
        for fn, txt, st in (("tri.vert", G.vert(G.VXY, "vec4(%s)" % ", ".join(map(str, VC))), "vert"), ("tri.frag", HD + "void main() { " + body + " }\n", "frag")):
            if runs is RUNSIOS and st == "frag": txt = HDIOS + "void main() { " + body + " }\n"
            open(f"{d}/{fn}", "w").write(txt)
            r = subprocess.run([g, "--target-env=vulkan1.1", "-fshader-stage=" + st, f"{d}/{fn}", "-o", f"{d}/{fn}.spv"], capture_output=True, text=True)
            if r.returncode: print("COMPILE FAIL", name, r.stderr[:400]); return 1
        e = G.W(exp); P[name] = f"0x{e:08x}"
        U = (f"ubo=1 u1h={HIOS} u1hoff=148 ubo2=1 u2f=0.0 u2off=0 need16=1" if runs is RUNSIOS else f"ubo=1 ubomap=1 ubol={UBO[0]} ubox={UBO[1]} uboy={UBO[2]}")
        J.append(f"{name} log {G.G4} format=bgra8 tiling=linear {U} expect=0x{e:08x} tol=2 dir=tex/{name}")
        print(name, P[name], [round(min(max(x, 0), 1), 4) for x in exp])
    open(d0 + "/jobs.txt", "w").write("\n".join(J) + "\n"); pj = json.dumps(P)
    open(d0 + "/predictions.json", "w").write(pj); open(d0 + "/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    return 0
if __name__ == "__main__":
    sys.exit(main(sys.argv[1], RUNS2 if sys.argv[2:] == ["2"] else RUNSIOS if sys.argv[2:] == ["ios"] else RUNSX if sys.argv[2:] == ["x"] else None))
