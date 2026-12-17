"""Batch intr1: fragment intrinsics that iOS's fragment refusals name (pvr/INTR-NOTES.md). Vendor driver only (captri +
vadump_gfx through sh/runcap.py). python3 intr_gen.py SPDIR -> SPDIR/fit, SPDIR/blind (jobs.txt, spec.json,
predictions.json + sha256 written before any capture).
Values: push colour c = (0x21, 0x5a, 0x96, 0xc3)/255 (uniform); H = fract(gl_FragCoord.x) = 0.5 at every pixel (a
varying-derived value, ISA-FRAG-NOTES b30); fwidth(gl_FragCoord.x * k) = |k| at every pixel. Every program writes one
colour, so the expected word is computed here (f16 value model, ISA-FRAG-NOTES 3.1). Operands are unequal everywhere,
and each channel takes a different operand order, so a swapped operand changes the picture."""
import hashlib, json, math, os, shutil, struct, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import paths  # noqa: E402

CB = (0x21, 0x5a, 0x96, 0xc3); X, Y, Z, W = [b / 255 for b in CB]
def f16(v): return struct.unpack("<e", struct.pack("<e", v))[0]
def byte(v): return int(math.floor(min(max(f16(v), 0.0), 1.0) * 255 + 0.5))
FH = ('#version 450\n#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require\n'
      'layout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\nlayout(location = 0) out vec4 o;\n')
PRE = "float H=fract(gl_FragCoord.x);vec4 c=p.c;"
S = []
def add(name, body, vals, kind, blind=False, half=False):
    out = tuple(byte(v) for v in vals); w = sum(b << 8 * i for i, b in enumerate(out))
    src = FH + "void main(){" + PRE + body + "}\n"
    S.append(dict(name=name, src=src, expect=w, blind=blind, kind=kind, half=half))

sat = lambda v: min(max(v, 0.0), 1.0)
# 1. saturate(f32) of computed values; clamp visible because the result is scaled by 0.5 afterwards
add("sat_a", "o=vec4(clamp(c.x*3.0-0.25,0.0,1.0)*0.5,clamp(c.w*2.0,0.0,1.0)*0.5,clamp(c.y-0.5,0.0,1.0)+0.25,c.w);",
    (sat(X*3-.25)*.5, sat(W*2)*.5, sat(Y-.5)+.25, W), "sat")
add("sat_h", "o=vec4(clamp(H*c.z*4.0,0.0,1.0)*0.5,clamp(H-c.x,0.0,1.0),c.y,c.w);", (sat(.5*Z*4)*.5, sat(.5-X), Y, W), "sat")
add("sat_one", "o=vec4(clamp(c.z+H,0.0,1.0)*0.25,c.y,c.z,c.w);", (sat(Z+.5)*.25, Y, Z, W), "sat")
add("B_sat", "o=vec4(c.x,clamp(c.w*H*3.0,0.0,1.0)*0.5,clamp(c.x-H,0.0,1.0)+0.1,c.w);", (X, sat(W*.5*3)*.5, sat(X-.5)+.1, W), "sat", True)
# 2. clamp(v2 varying-derived, uniform lo, uniform hi)
cl = lambda v, a, b: min(max(v, a), b)
add("clamp_u", "vec2 v=vec2(H*0.2,H*1.6);vec2 r=clamp(v,c.xx,c.zz);o=vec4(r,c.y,c.w);", (cl(.1, X, Z), cl(.8, X, Z), Y, W), "clamp")
add("clamp_k", "vec2 v=vec2(H*c.y,H+c.w);vec2 r=clamp(v,vec2(0.3,0.1),vec2(0.9,0.6));o=vec4(r,c.x,c.w);", (cl(.5*Y, .3, .9), cl(.5+W, .1, .6), X, W), "clamp")
add("clamp_mid", "vec2 v=vec2(H*c.z,H*c.w);vec2 r=clamp(v,c.xx,c.yy);o=vec4(r*2.0,c.x,c.w);", (2*cl(.5*Z, X, Y), 2*cl(.5*W, X, Y), X, W), "clamp")
add("B_clamp", "vec2 v=vec2(H*1.8,H*0.1);vec2 r=clamp(v,c.yx,c.ww);o=vec4(r.yx,c.z,c.w);", (cl(.05, X, W), cl(.9, Y, W), Z, W), "clamp", True)
# 3. sqrt / inversesqrt f32
add("sqrt_u", "o=vec4(sqrt(c.x),sqrt(c.z*H),c.y,c.w);", (math.sqrt(X), math.sqrt(Z*.5), Y, W), "sqrt")
add("rsq_u", "o=vec4(inversesqrt(c.w*16.0),inversesqrt(H*8.0+c.x),c.y,c.w);", (1/math.sqrt(W*16), 1/math.sqrt(4+X), Y, W), "rsqrt")
add("B_sqrt", "o=vec4(c.x,sqrt(c.y*H),inversesqrt(c.w*9.0),c.w);", (X, math.sqrt(Y*.5), 1/math.sqrt(W*9), W), "sqrt", True)
# 4. derivatives (fwidth = |dFdx| + |dFdy|)
add("fw_x", "o=vec4(fwidth(gl_FragCoord.x*c.x),fwidth(gl_FragCoord.y*c.z),c.y,c.w);", (X, Z, Y, W), "fwidth")
add("fw_xy", "o=vec4(fwidth(gl_FragCoord.x*0.25+gl_FragCoord.y*0.125),c.y,c.z,c.w);", (.375, Y, Z, W), "fwidth")
add("dfdx", "o=vec4(dFdx(gl_FragCoord.x*0.3),dFdy(gl_FragCoord.y*0.6),c.y,c.w);", (.3, .6, Y, W), "fwidth")
add("B_fw", "o=vec4(c.x,fwidth(gl_FragCoord.y*c.w*0.5),c.z,c.w);", (X, W*.5, Z, W), "fwidth", True)
# 5. dot(v2, v2): channels use different pairs
add("dot_uu", "o=vec4(dot(c.xy,c.zw),dot(c.yx,vec2(0.5,0.25)),c.z,c.w);", (X*Z+Y*W, Y*.5+X*.25, Z, W), "dot")
add("dot_hu", "o=vec4(dot(vec2(H,H*0.5),c.xw),c.y,c.z,c.w);", (.5*X+.25*W, Y, Z, W), "dot")
add("dot_hh", "vec2 a=vec2(H*c.x,H+c.y);o=vec4(dot(a,vec2(H*0.5,c.z)),c.y,c.z,c.w);", (.5*X*.25+(.5+Y)*Z, Y, Z, W), "dot")
add("B_dot", "o=vec4(c.x,dot(c.wz,vec2(H,0.125)),c.z,c.w);", (X, W*.5+Z*.125, Z, W), "dot", True)
# 6. mix(a, b, t) f32
mx = lambda a, b, t: a*(1-t)+b*t
add("mix_u", "o=vec4(mix(c.x,c.w,c.y),mix(c.z,c.x,0.75),c.y,c.w);", (mx(X, W, Y), mx(Z, X, .75), Y, W), "mix")
add("mix_h", "o=vec4(mix(c.w,H*0.1,c.z),c.y,c.z,c.w);", (mx(W, .05, Z), Y, Z, W), "mix")
add("B_mix", "o=vec4(c.x,mix(H,c.x,c.w),c.z,c.w);", (X, mx(.5, X, W), Z, W), "mix", True)
# 7. floor
add("floor_h", "o=vec4(floor(c.w*3.0)*0.25,floor(H*5.0)*0.125,c.y,c.w);", (math.floor(W*3)*.25, math.floor(2.5)*.125, Y, W), "floor")
add("B_floor", "o=vec4(c.x,floor(c.z*5.0+H)*0.1,c.z,c.w);", (X, math.floor(Z*5+.5)*.1, Z, W), "floor", True)
# 8. 16-bit forms (float16_t); output converted to f32
HP = "f16vec4 h=f16vec4(c);float16_t hh=float16_t(H);"
add("h_max", HP + "o=vec4(max(h.x,h.z*hh),min(h.w,h.y+hh),h.z,h.w);", (max(X, Z*.5), min(W, Y+.5), Z, W), "f16", half=True)
add("h_sat", HP + "o=vec4(clamp(h.x*float16_t(3.0)-hh,float16_t(0.0),float16_t(1.0))*float16_t(0.5),h.y,h.z,h.w);", (sat(X*3-.5)*.5, Y, Z, W), "f16", half=True)
add("h_fma", HP + "f16vec4 r=fma(h,h.wzyx,f16vec4(0.125,0.25,0.0625,0.0));o=vec4(r);", (X*W+.125, Y*Z+.25, Z*Y+.0625, W*X), "f16", half=True)
add("h_fw", HP + "o=vec4(fwidth(float16_t(gl_FragCoord.x)*h.z),h.y,h.z,h.w);", (Z, Y, Z, W), "f16", half=True)
add("h_dot", HP + "o=vec4(dot(h.xy,h.wz),dot(h.zx,f16vec2(hh,0.25)),h.z,h.w);", (X*W+Y*Z, Z*.5+X*.25, Z, W), "f16", half=True)
add("h_rsq", HP + "o=vec4(inversesqrt(h.w*float16_t(16.0)),h.y,h.z,h.w);", (1/math.sqrt(W*16), Y, Z, W), "f16", half=True)
add("B_h_max", HP + "o=vec4(h.x,max(h.w*hh,h.y),min(h.x+hh,h.z),h.w);", (X, max(W*.5, Y), min(X+.5, Z), W), "f16", True, half=True)
add("B_h_fma", HP + "f16vec4 r=fma(h.yxwz,h,f16vec4(0.0,0.125,0.25,0.0625));o=vec4(r);", (Y*X, X*Y+.125, W*Z+.25, Z*W+.0625), "f16", True, half=True)
add("B_h_sat", HP + "o=vec4(h.x,clamp(h.w*float16_t(2.0)-hh,float16_t(0.0),float16_t(1.0))*float16_t(0.5),h.z,h.w);", (X, sat(W*2-.5)*.5, Z, W), "f16", True, half=True)

def pred(s):  # frozen here: predicted group shapes per kind (rules from FLT/FLOW/ISA-FRAG notes; [guess] where none)
    R = dict(sat="3-word clamp group (FLOW-NOTES 4, compute) or fma + saturate bit; the picture checks the value [fit-from-compute]",
             clamp="max then min groups per channel (fmin/fmax rule fadd+17,44,53 / +48) [fit-from-compute]",
             sqrt="one transcendental group per channel [guess: no capture]", rsqrt="one transcendental group per channel [guess]",
             fwidth="derivative groups; value must equal |k| [guess: no capture]", dot="fma chain, 2 groups per dot [guess]",
             mix="sub + fma (FLOW-NOTES 4 mix row) [fit]", floor="2-word convert form, source in C (FLOW-NOTES 4) [blind 1/1 compute]",
             f16="16-bit ALU groups: word 2 bit 75 half keep (ISA-FRAG 3.4) [guess]")
    return dict(name=s["name"], kind=s["kind"], expect=f"0x{s['expect']:08x}", rule=R[s["kind"]])
def main(out):
    g = paths.glslc(); bad = 0
    assert len(S) <= 40 and sum(s["blind"] for s in S) >= 9, (len(S), sum(s["blind"] for s in S))
    cap6 = os.path.join(os.path.dirname(out), "cap6", "push")
    for sub in ("fit", "blind"):
        shutil.rmtree(f"{out}/{sub}", ignore_errors=True)
        SS = [s for s in S if s["blind"] == (sub == "blind")]; J = []
        os.makedirs(f"{out}/{sub}/push", exist_ok=True)
        for b in ("captri", "vadump_gfx.so", "fulllog_gfx.so"): shutil.copy(os.path.join(cap6, b), f"{out}/{sub}/push/")
        if os.path.exists(f"{out}/captri12"): shutil.copy(f"{out}/captri12", f"{out}/{sub}/push/captri")  # pvr/captri12.c: f16 enabled
        for s in SS:
            d = f"{out}/{sub}/push/f/{s['name']}"; os.makedirs(d)
            open(d + "/tri.frag", "w").write(s["src"]); shutil.copy(os.path.join(paths.D, "sh", "tri.vert"), d + "/tri.vert")
            for x in ("tri.frag", "tri.vert"):
                r = subprocess.run([g, "-o", f"{d}/{x}.spv", f"{d}/{x}"], capture_output=True, text=True)
                if r.returncode: print("COMPILE FAIL", s["name"], r.stderr[:300]); bad += 1
            J.append(f"{s['name']} va colour=0x{sum(b << 8 * i for i, b in enumerate(CB)):08x} expect=0x{s['expect']:08x} tol=2 dir=f/{s['name']}")
        open(f"{out}/{sub}/jobs.txt", "w").write("\n".join(J) + "\n")
        json.dump([{k: v for k, v in s.items() if k != "src"} for s in SS], open(f"{out}/{sub}/spec.json", "w"), indent=0)
        pj = json.dumps([pred(s) for s in SS], indent=0); open(f"{out}/{sub}/predictions.json", "w").write(pj)
        open(f"{out}/{sub}/predictions.sha256", "w").write(hashlib.sha256(pj.encode()).hexdigest() + "\n")
    print(f"{len(S)} runs, {sum(s['blind'] for s in S)} blind; failures {bad}"); return bad
if __name__ == "__main__":
    sys.exit(1 if main(sys.argv[1]) else 0)
