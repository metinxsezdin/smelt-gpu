#!/usr/bin/env python3
"""Batch ir24 (vendor captures, own GLSL only; prepared, runs under the standing rules when the phone is free): the
register-register forms of the integer ops, so a constant can come from a shared register (PDS-loaded) instead of an
immediate. q = rgba8 uint attribute 38 48 58 68 (56 72 88 104); u = uint(u.a.x * 128.0) = 37 (vpush, captri6 default UV).
usage: genintr.py CAPDIR [--push-from DIR] [--list]
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import RUNS, FMOVE, VH, unorm8, word, Fraction as F
RUNS.clear(); g8.MAXRUNS = 24; g8.BLINDMIN = 6
H = F(1, 4)
X, Y, Z, W = 56, 72, 88, 104
U = 37
D = ('layout(location = 1) in uvec4 q;\nlayout(push_constant) uniform P { mat4 m; vec4 a; vec4 b; } u;\n'
     'layout(location = 0) out vec4 v;\n')


def iop(n, pre, expr, val, d, q, blind=False):
    assert F(1, 64) <= F(val, d) <= F(63, 64), (n, val, d)
    vert = VH + D + 'void main() {\n  %suint r = %s;\n  v = vec4(float(r) / %d.0, 0.25, 0.25, 0.25);\n  gl_Position = pos;\n}\n' % (pre, expr, d)
    RUNS[n] = dict(fam='R', blind=blind, args='vb=1 vcomp=4 vpush=1 a2f=41 a2sz=4', q=q, exp=word([unorm8(x) for x in [F(val, d), H, H, H]]),
                   tol=1, vert=vert, frag=FMOVE, comps=[], vals=[float(val) / d, .25, .25, .25])


SU = 'uint s = uint(u.a.x * 128.0); '
SA = 'uint k = q.y >> 4u; '          # 4, from a register
iop('r_add', '', 'q.x + q.y', X + Y, 256, 'add reg reg')
iop('r_sub', '', 'q.y - q.x', Y - X, 32, 'sub reg reg')
iop('r_mul', '', 'q.x * q.y', X * Y, 8192, 'mul reg reg')
iop('r_and', '', '(q.x & q.y) + 1u', (X & Y) + 1, 128, 'and reg reg')
iop('r_or', '', 'q.x | q.y', X | Y, 128, 'or reg reg')
iop('r_xor', '', 'q.x ^ q.y', X ^ Y, 128, 'xor reg reg')
iop('r_shl', SA, 'q.x << k', X << 4, 1024, 'shl by a register')
iop('r_shr', SA, 'q.w >> k', W >> 4, 16, 'shr by a register')
iop('r_addu', SU, 'q.x + s', X + U, 128, 'add uniform-derived register')
iop('r_mulu', SU, 'q.x * s', X * U, 4096, 'mul uniform-derived register')
iop('r_andu', SU, '(q.x & s) + 1u', (X & U) + 1, 64, 'and uniform-derived register')
iop('r_shlu', SU, 'q.x << (s & 7u)', X << (U & 7), 4096, 'shl by uniform-derived register')
iop('xr_and', '', '(q.z & q.w) + 1u', (Z & W) + 1, 128, 'and z w', blind=True)
iop('xr_xor', '', 'q.w ^ q.x', W ^ X, 128, 'xor w x', blind=True)
iop('xr_mul', '', 'q.x * q.z', X * Z, 8192, 'mul x z', blind=True)
iop('xr_sub', '', 'q.w - q.x', W - X, 64, 'sub w x', blind=True)
iop('xr_oru', SU, 'q.x | s', X | U, 64, 'or uniform-derived', blind=True)
iop('xr_shru', SU, 'q.w >> (s & 7u)', W >> (U & 7), 4, 'shr by uniform-derived', blind=True)

g8.PRED = """ir24 predictions (written before any run)
R1 add reg reg is the i_addv form (000208b0 01b02020 040c0898 ...) with only register fields changed; sub is the same
   group with a negate bit.
R2 mul/and/or/xor/shl/shr with a register operand use the same op families as their immediate forms (0xa0 for add/mul,
   0x78 for the bit ops), with the immediate bits replaced by a source field.
R3 a uniform-derived operand (s = uint(u.a.x * 128)) is a 0x4a convert group into a temp, then the register form.
"""

if __name__ == '__main__':
    sys.argv[0] = 'genintr'
    sys.exit(g8.main())
