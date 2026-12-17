#!/usr/bin/env python3
"""Batch fh16 (prepared, NOT run; vendor captures, own GLSL only): 16-bit uniform loads in a FRAGMENT program.
iw20 (geninti.py) proved the vertex form only (the shared DMA delivers the half, f16 load group 04909fad 80404008).
Same data and buffer as iw20 (captri6 ubo=1 f16=1; SO at byte 64: s0.y = 1.75 as f16 / 0x3f00 as u16, s1.y = 1.625).
Question: which fragment group reads a half uniform as f32 (and a u16 one), and does the DMA again select the half.
usage: genfh16.py CAPDIR --push-from SP/iw20/push   (captri6 with vm/f16; the default captri3 refuses vm)
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import RUNS, VH, unorm8, word, Fraction as F
RUNS.clear(); g8.MAXRUNS = 4; g8.BLINDMIN = 1
H = F(1, 4)
EXT = '#extension GL_EXT_shader_16bit_storage : require\n#extension GL_EXT_shader_explicit_arithmetic_types : require\n'
UB = 'layout(set = 0, binding = 3) uniform U { layout(offset = 64) %s s0; layout(offset = 68) %s s1; } u;\n'
VERT = VH + 'void main() { gl_Position = pos; }\n'


def f16(n, typ, expr, val, q, blind=False):
    frag = '#version 450\n' + EXT + UB % (typ, typ) + 'layout(location = 0) out vec4 o;\n' + \
        'void main() { o = vec4(%s, 0.25, 0.25, 0.25); }\n' % expr
    RUNS[n] = dict(fam='FH', blind=blind, args='vb=1 vcomp=4 vm=1 ubo=1 f16=1', q=q,
                   exp=word([unorm8(F(val)), unorm8(H), unorm8(H), unorm8(H)]), tol=1, vert=VERT, frag=frag, comps=[],
                   vals=[val, .25, .25, .25])


f16('f_ld16h', 'f16vec2', 'float(u.s0.y) * 0.25', 1.75 * 0.25, 'fragment f16 load, high half of so.x')
f16('f_ld16u', 'u16vec2', 'float(uint(u.s0.y)) / 65536.0', 0x3f00 / 65536, 'fragment u16 load, high half of so.x')
f16('f_hmul', 'f16vec2', 'float(u.s0.y * u.s1.y) * 0.125', 1.75 * 1.625 * 0.125, 'fragment half * half (f16 ALU or f32)')
f16('xf_ld16h', 'f16vec2', 'float(u.s1.y) * 0.25', 1.625 * 0.25, 'fragment f16 load, high half of so.y', blind=True)

g8.PRED = """fh16 predictions (written before any run)
FH1 as iw20 W3: the DMA brings the half; the fragment reads it with an f16-source f32 group (the vertex load 04909fad
    80404008 with the fragment bank), f_ld16h and xf_ld16h give identical USC.
FH2 u16: one 0x4a unpack/convert group, f_ld16u differs from f_ld16h only in that group.
"""

if __name__ == '__main__':
    sys.argv[0] = 'genfh16'
    sys.exit(g8.main())
