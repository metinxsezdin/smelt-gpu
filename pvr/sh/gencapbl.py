#!/usr/bin/env python3
"""Capture batch "capbl" (prepared, NOT run): the blended write of a computed colour. 4 runs, BGRA8 single target 32x32,
premultiplied over (blend=3: ONE / ONE_MINUS_SRC_ALPHA, add, mask 0xf), each with its unblended twin:
  bl1_alu_pm  / bl1_alu_nb   o = vec4(p.c.rgb * p.c.a, p.c.a)  (an ALU result is written, not the packed push colour)
  bl3_vary_pm / bl3_vary_nb  o = v0 (varying colour, constant per vertex)
Reduced from plan.txt (bl1-bl4, 4 blended runs without twins): bl2 (RGBA8) and bl4 (sampled, BGRA8) dropped because b02
(format not in the blend word) and pmlin (packed-output premul word f4b234aa) already answer them; twins added so the
diff isolates the blend. Predictions (frozen in predict.txt with its hash before any run):
  - each _pm program = its _nb twin's per-pixel words except the final write word (twin: 8012686a family), [guess]
  - the per-draw/ISPA side: ISPA bit 25 set in _pm only [meas rule, TEXTURE-NOTES 12.4]
  - pictures: _nb = the source colour; _pm = premultiplied over the clear 0xff400000, +-1 per channel.
usage: gencapbl.py OUTDIR [--spv]
"""
import os, sys, subprocess
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap6 as G6
from gentex import TRI_VERT, VARY_VERT, CLEAR, word, bytes_, unorm_hd

PM = 0x80602010                       # push colour (rgb <= a), as cap6 b01
VC = (33 / 255, 90 / 255, 150 / 255, 195 / 255)
PC = 'layout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\n'
FR_ALU = '#version 450\n' + PC + 'layout(location = 0) out vec4 o;\nvoid main() { o = vec4(p.c.rgb * p.c.a, p.c.a); }\n'
FR_VARY = '#version 450\nlayout(location = 0) in vec4 v0;\nlayout(location = 0) out vec4 o;\nvoid main() { o = v0; }\n'
VERT_V = VARY_VERT.replace('@EXPR@', 'vec4(%r, %r, %r, %r)' % VC)

b = [c / 255.0 for c in bytes_(PM)]
SRC_ALU = word([unorm_hd(b[i] * b[3]) for i in range(3)] + [unorm_hd(b[3])])
SRC_VARY = word([unorm_hd(x) for x in VC])
B = 'format=bgra8 tol=1'
J = [  # name, args, vertex, fragment, expected pixel
    ('bl1_alu_nb', B + ' colour=0x%08x' % PM, TRI_VERT, FR_ALU, SRC_ALU),
    ('bl1_alu_pm', B + ' blend=3 colour=0x%08x' % PM, TRI_VERT, FR_ALU, G6.blend(SRC_ALU, CLEAR, 3)),
    ('bl3_vary_nb', B, VERT_V, FR_VARY, SRC_VARY),
    ('bl3_vary_pm', B + ' blend=3', VERT_V, FR_VARY, G6.blend(SRC_VARY, CLEAR, 3)),
]
WORDS = {'nb': 'per-pixel program ends in a write of an ALU result (8012686a family), no f4b234aa; ISPA bit 25 clear',
         'pm': 'same words as the twin except the final write word (new, unknown); ISPA bit 25 set'}


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    out = os.path.abspath(a[0]); bad = 0
    os.makedirs(os.path.join(out, 'push', 'tex'), exist_ok=True)
    for n, args, vs, fs, e in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d, exist_ok=True)
        for fn, src, st in (('tri.vert', vs, 'vert'), ('tri.frag', fs, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            if '--spv' in a:
                q = subprocess.run([G6.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
                bad += q.returncode != 0
                if q.returncode: print(q.stderr)
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'predict.txt'), 'w') as p:
        for n, args, vs, fs, e in J:
            j.write('%s va %s expect=0x%08x dir=tex/%s\n' % (n, args, e, n))
            p.write('%s expect=0x%08x words: %s\n' % (n, e, WORDS[n[-2:]]))
    print('%d runs, %d compile failures' % (len(J), bad)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
