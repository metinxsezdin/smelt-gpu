#!/usr/bin/env python3
"""Batch v10 (one vendor capture, own GLSL only): exactly 10 vertex outputs, all read by the fragment, to measure the
VDM vertex block header for 10 outputs. Vertex: gl_Position = u.m * pos (4), a = half4 colour attribute (4), b = uv
float2 attribute (2); fragment o = vec4(a.x * b.y, a.y * b.x, a.z + b.x, a.w) reads all six varying components.
captri6 values as genvs54 (vm=1 identity picture, HC = 0.75 0.5 0.25 1, uv 0.25 0.75): o = (0.5625, 0.125, 0.5, 1).
Linear 32x32 RGBA8. Prediction (written before the run, TARGET4-NOTES 14): header = 10 << 19 | low, low 80 or 81
(0x08500050 or 0x08500051), from the 20 fits floor/ceil(A / (n + b)) + c of the known 4/5/6/8/12 headers.
usage: genv10.py CAPDIR [--list]
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import genvs54 as v
import gencap8 as g8
from gencap8 import Fraction as F
v.RUNS.clear(); g8.BLINDMIN = 0
VERT = (v.HD + v.CD + v.UBO1 + 'layout(location = 0) noperspective out mediump vec4 a;\nlayout(location = 1) noperspective out vec2 b;\n'
        'void main() {\n  gl_Position = u.m * pos;\n  a = c;\n  b = q;\n}\n')
FRAG = ('#version 450\nlayout(location = 0) noperspective in mediump vec4 a;\nlayout(location = 1) noperspective in vec2 b;\n'
        'layout(location = 0) out vec4 o;\nvoid main() { o = vec4(a.x * b.y, a.y * b.x, a.z + b.x, a.w); }\n')
HC, UV = v.HC, v.UVA
VALS = [HC[0] * UV[1], HC[1] * UV[0], HC[2] + UV[0], HC[3]]
v.run('v10_all', 'S', VERT, FRAG, VALS, '10 vertex outputs, all read', 'vb=1 vcomp=4 vm=1 a2=4 a3=1 ubo=1 tiling=linear')
g8.PRED = """v10 prediction (written before the run)
V10 VDM vertex block header for 10 outputs = 0x0850xxxx with low field 80 (0x08500050) or 81 (0x08500051).
"""

if __name__ == '__main__':
    sys.argv[0] = 'genv10'
    sys.exit(g8.main())
