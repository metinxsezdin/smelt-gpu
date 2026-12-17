#!/usr/bin/env python3
"""Batch ci40 (vendor captures, own GLSL only; prepared, run only when PHONE-STOP is cleared): what stays open after vs54 and
cap22. U = which part of a uniform buffer is DMA'd (used range) and what sits below the buffers in S0-S7; I = integer ALU
groups one at a time (one component, q.x = 56 from an rgba8 uint attribute, bytes 38 48 58 68), constants varied so a
single field moves. captri = pvr/captri6.c. Fit in CAPDIR, blind in CAPDIR/blind (scored once, after the rules are frozen).
usage: genint.py CAPDIR [--push-from DIR] [--list]
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import RUNS, FMOVE, VH, unorm8, word, Fraction as F
RUNS.clear(); g8.MAXRUNS = 40; g8.BLINDMIN = 10
H = F(1, 4)
X, Y, Z, W = 0x38, 0x48, 0x58, 0x68
SO = [F(1, 2), F(1, 4), F(1, 8), F(3, 8)]


def run(n, fam, vert, vals, q, args, blind=False):
    for x in vals: assert F(1, 64) <= x <= F(63, 64), (n, float(x))
    RUNS[n] = dict(fam=fam, blind=blind, args=args, q=q, exp=word([unorm8(x) for x in vals]), tol=1, vert=vert, frag=FMOVE,
                   comps=[], vals=[float(x) for x in vals])


# ---- I: one integer op on q.x (uint 56), result / D to v.x; v.yzw constant
UD = 'layout(location = 1) in uvec4 q;\nlayout(location = 0) out vec4 v;\n'
IA = 'vb=1 vcomp=4 a2f=41 a2sz=4'


def iop(n, expr, val, d, q, blind=False):
    vert = VH + UD + 'void main() {\n  v = vec4(float(%s) / %d.0, 0.25, 0.25, 0.25);\n  gl_Position = pos;\n}\n' % (expr, d)
    run(n, 'I', vert, [F(val, d), H, H, H], q, IA, blind)


for k in (1, 2, 4, 8, 16): iop('i_add%d' % k, 'q.x + %du' % k, X + k, 128, 'add immediate %d' % k)
for k in (2, 3, 5): iop('i_mul%d' % k, 'q.x * %du' % k, X * k, 512, 'multiply immediate %d' % k)
for k in (1, 2, 3, 5): iop('i_shr%d' % k, 'q.x >> %du' % k, X >> k, 64, 'shift right %d' % k)
for k in (1, 2): iop('i_shl%d' % k, 'q.x << %du' % k, X << k, 256, 'shift left %d' % k)
for k in (7, 15, 31, 63): iop('i_and%d' % k, '(q.x & %du) + 1u' % k, (X & k) + 1, 64, 'and mask %d' % k)
iop('i_or', 'q.x | 3u', X | 3, 64, 'or 3')
iop('i_xor', 'q.x ^ 5u', X ^ 5, 64, 'xor 5')
iop('i_addv', 'q.x + q.y', X + Y, 256, 'add two attribute components')
iop('i_bfe', 'bitfieldExtract(q.x, 3, 3) + 1u', ((X >> 3) & 7) + 1, 16, 'bitfieldExtract 3,3')
iop('i_cvt', 'q.x', X, 64, 'uint to float alone')
iop('xi_add3', 'q.x + 3u', X + 3, 128, 'add immediate 3', blind=True)
iop('xi_mul7', 'q.x * 7u', X * 7, 512, 'multiply immediate 7', blind=True)
iop('xi_shr4', 'q.x >> 4u', X >> 4, 16, 'shift right 4', blind=True)
iop('xi_and3', '(q.x & 3u) + 1u', (X & 3) + 1, 16, 'and mask 3', blind=True)
iop('xi_shl3', 'q.x << 3u', X << 3, 512, 'shift left 3', blind=True)
iop('xi_xor9', 'q.x ^ 9u', X ^ 9, 64, 'xor 9', blind=True)
iop('xi_addz', 'q.x + q.z', X + Z, 256, 'add q.x + q.z', blind=True)
iop('xi_bfe2', 'bitfieldExtract(q.x, 2, 4) + 1u', ((X >> 2) & 15) + 1, 16, 'bitfieldExtract 2,4', blind=True)
# ---- U: used range of a uniform buffer (captri6 vm=1: m identity-like, so = 0.5 0.25 0.125 0.375, b = 0 0 0.125 0)
VU = ('#version 450\nlayout(location = 0) in vec4 pos;\nlayout(location = 1) in vec2 q;\n'
      'layout(set = 0, binding = 3) uniform U { mat4 m; vec4 so; vec4 b; } u;\n%s'
      'layout(location = 0) out vec4 v;\nvoid main() {\n  gl_Position = %s;\n  v = %s;\n}\n')
U2 = 'layout(set = 0, binding = 4) uniform U2 { layout(offset = %d) vec4 so; } u2;\n'
UA = 'vb=1 vcomp=4 vm=1 a2=4 '
run('u_so', 'U', VU % ('', 'pos', 'vec4(u.so.xy, 0.25, 0.25)'), [SO[0], SO[1], H, H], 'UBO: only so used (offset 64)', UA + 'ubo=1')
run('u_soz', 'U', VU % ('', 'pos', 'vec4(u.so.z, 0.25, 0.25, 0.25)'), [SO[2], H, H, H], 'UBO: one float at offset 72', UA + 'ubo=1')
run('u_b', 'U', VU % ('', 'pos', 'vec4(u.b.z + 0.25, 0.25, 0.25, 0.25)'), [F(3, 8), H, H, H], 'UBO: only b.z (offset 88)', UA + 'ubo=1')
run('u_mso', 'U', VU % ('', 'u.m * pos', 'vec4(u.b.z + 0.25, 0.25, 0.25, 0.25)'), [F(3, 8), H, H, H], 'UBO: m and b (gap so)', UA + 'ubo=1')
run('u_two', 'U', VU % (U2 % 16, 'pos', 'vec4(u2.so.w, u.so.x, 0.25, 0.25)'), [SO[3], SO[0], H, H], 'two UBOs, one value each', UA + 'ubo=2 ubo2off=16')
run('u_m2', 'U', VU % (U2 % 0, 'u.m * pos', 'vec4(u2.so.y, 0.25, 0.25, 0.25)'), [SO[1], H, H, H], 'matrix + one float of UBO2', UA + 'ubo=2')
run('xu_soy', 'U', VU % ('', 'pos', 'vec4(u.so.y, 0.25, 0.25, 0.25)'), [SO[1], H, H, H], 'UBO: one float at offset 68', UA + 'ubo=1', blind=True)
run('xu_two48', 'U', VU % (U2 % 48, 'u.m * pos', 'vec4(u2.so.zw, u.so.x, 0.25)'), [SO[2], SO[3], SO[0], H], 'two UBOs, so at 48', UA + 'ubo=2 ubo2off=48', blind=True)

g8.PRED = """ci40 predictions (written before any run; the I field rules are frozen after the fit runs, before blind)
U1 each uniform buffer is one DMA of the used byte range [first used, last used] rounded to words: src = base + first
   used offset, ctrl = last << 31 | 1 << 28 | dstS << 13 | words (vs54). u_so: 4 words from base + 64; u_soz: 1 word
   from base + 72; u_mso: 24 words (m to b, the gap so included) or two DMAs (one per member).
U2 S0..S3 per UBO below the buffer data hold the buffer address (2 words) and size (guess).
I1 same op, other constant: one field of the group changes (an immediate), the op fields stay.
I2 add/mul are the 0xa0 groups, shift/and/or/xor/bitfieldExtract the 0x78 groups, uint -> float one 0x4a group.
"""

if __name__ == '__main__':
    sys.argv[0] = 'genint'
    sys.exit(g8.main())
