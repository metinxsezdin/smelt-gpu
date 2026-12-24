#!/usr/bin/env python3
"""Capture package capfull: 4d2ac5 and 3f294e whole, with the gamma tables behind their flags (byte 153 of the uniforms), in our own GLSL. Compile only.
usage: gencapfull.py OUTDIR       writes the package
       gencapfull.py shaders DIR  the shaders alone (pvr/sh/geninplace.py draws with them)
What for: the picture that our short programs are held against must be drawn by iOS's function as near as we can write it, not by the short form again. This asks what the vendor makes of it."""
import glob, hashlib, inspect, json, os, shutil, subprocess, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); LEARN = os.path.join(HERE, '..', 'tools', 'learn'); sys.path[:0] = [HERE, LEARN, os.path.join(HERE, '..', 'tools')]
import gencapcopy as cc
HEAD = cc.HEAD.replace('  layout(offset = 148) f16vec2 t;\n', '  layout(offset = 148) f16vec2 t;\n  layout(offset = 152) uint f;\n').replace('layout(location = 0) noperspective in vec2 uv;', '''layout(std430, set = 0, binding = 7) readonly buffer T { float16_t first[32768]; float16_t second[32768]; } g;
layout(location = 0) noperspective in vec2 uv;''').replace('void main() {', '''uint at(float x) { return (packHalf2x16(vec2(x, 0.0)) & 0xffffu) >> 1; }
vec3 one(vec3 c) { return vec3(float(g.first[at(c.r)]), float(g.first[at(c.g)]), float(g.first[at(c.b)])); }
vec3 two(vec3 c) { return vec3(float(g.second[at(c.r)]), float(g.second[at(c.g)]), float(g.second[at(c.b)])); }
void main() {''')
assert HEAD.count('uint f;') == 1 and HEAD.count('buffer T') == 1 and HEAD.count('uint at(') == 1
H = lambda x: 'vec3(f16vec3(%s))' % x


def shaders():
    """name -> (write masks, text). Both as iOS's: a colour through the first table, scaled, a half, through the second; the copy with its guard against infinities"""
    copy = '''  vec4 d = vec4(f16vec4(subpassLoad(c0)));
  bool on = ((u.f >> 8) & 1u) != 0u;
  if (on) d.rgb = one(d.rgb);
  d.rgb = %s;
  if (on) d.rgb = two(d.rgb);
  float n = float(float16_t(d.r + d.g)); n = float(float16_t(n + d.a)); n = float(float16_t(n + d.b));
  bool k = (packHalf2x16(vec2(n, 0.0)) & 0x7c00u) == 0x7c00u, a = (packHalf2x16(vec2(d.a, 0.0)) & 0x7c00u) == 0x7c00u;
  d = mix(d, vec4(0.0, 0.0, 0.0, a ? 1.0 : d.a), bvec4(k));
  o = vec4(%s, d.a);
''' % (H('d.rgb * float(u.s.x)'), H('float(u.t.x) * d.rgb'))
    cc.S.clear(); cc.shape('all', True, True); t = cc.S.pop()['frag']; body = t[t.index('void main() {\n') + 14:t.index('  vec4 x = ')]; G = 'float g = float(float16_t(clamp('; assert body.count(G) == 1 and body.count('0.0, 1.0)));\n') == 1
    body = body.replace('float g = float', 'float w = float')                                         # g is the tables' name
    # The coverage goes through the tables' first scale and flag too, but only its alpha is used: iOS's module does that, and the vendor drops it.
    shape = body + '''  bool on = ((u.f >> 8) & 1u) != 0u, below = ((u.f >> 9) & 1u) != 0u;
  vec4 x = vec4(f16vec4(subpassLoad(c0))), y = vec4(f16vec4(subpassLoad(c1)));
  x.rgb = %s;
  vec4 m = vec4(vec3(w), w);
  if (on) m.rgb = one(m.rgb);
  m.rgb = %s;
  if (on) m.rgb = two(m.rgb);
  if (below) y.rgb = one(y.rgb);
  y.rgb = %s;
  if (below) y.rgb = two(y.rgb);
  vec4 z = vec4(f16vec4(mix(y, x, m.a)));
  o = vec4(%s, z.a);
''' % (H('float(u.t.y) * x.rgb'), H('m.rgb * float(u.s.x)'), H('y.rgb * float(u.s.y)'), H('float(u.t.x) * z.rgb'))
    # As iOS's modules are marked: every operation exact, none contracted.
    exact = lambda b: b.replace('  vec4 d = ', '  precise vec4 d = ').replace('  vec4 x = ', '  precise vec4 x = ').replace('  vec4 z = ', '  precise vec4 z = ').replace('  vec2 a = ', '  precise vec2 a = ').replace('  float d = ', '  precise float d = ')
    return {'copy_full': ('0f0', HEAD % (1, copy)), 'shape_full': ('f00', HEAD % (0, shape)), 'copy_full_p': ('0f0', HEAD % (1, exact(copy))), 'shape_full_p': ('f00', HEAD % (0, exact(shape)))}


PRED = '''Frozen before the run.
CONTROL: ctl_all has, word for word, the program capmat's `all` has (as in capcopy and capkeep).
WHAT IS ASKED: is the vendor's compile of iOS's functions written whole, with the gamma tables behind their flags, iOS's live program? For each function by itself, with either form (plain, or _p with
  `precise`): on the way it takes with the flags clear, the expressions of the four channels are the live program's, every rounding included, by pvr/tools/learn/symrun.py; for the shape the coverage too.
GOOD: they are. Then the picture drawn by this form is iOS's function's picture, and may be the reference for our short programs (capkeep's cp_k1 and rr_k1).
NOT GOOD: any difference; it is reported, and the reference is called what it then is. The number of words beside the live program's (310 and 407) is told, and decides nothing.
EXPECTED: the roundings that the short forms needed asked for stand by themselves here, for the tables need the halves.
'''
README = '''capfull (written by pvr/sh/gencapfull.py, NOT run). Own GLSL, %(n)d fragment programs with a small vertex program, one job.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in neither push/captri nor push/captri_fstop (checked at build).
What for: iOS's 4d2ac5 and 3f294e whole, with their gamma tables behind the flags: the reference for the pictures of our short programs.
Needs what capkeep had, and 16-bit storage in storage buffers. Without one a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=%(n)d bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/capfull --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/capfull && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/capfull --phone /data/local/tmp/smeltcapfull
Time: about %(sec)d s.
After the run:  grep -l "OWN masks" out/*.out | wc -l  must print %(n)d
'''


def main(d):
    cc.keep(); ctl = cc.S[0]; L = [dict(ctl)] + [dict(name=n, masks=k + ' table=1', frag=t, vert3=cc.VERT, why=n) for n, (k, t) in shaders().items()]
    cc.shaders = lambda: L; cc.PRED, cc.README = PRED, README; cc.main(d)


if __name__ == '__main__':
    if len(sys.argv) == 3 and sys.argv[1] == 'shaders':
        for n, (_, t) in shaders().items(): open('%s/%s.frag' % (sys.argv[2], n), 'w').write(t)
    elif len(sys.argv) == 2: main(sys.argv[1])
    else: raise SystemExit(__doc__)
