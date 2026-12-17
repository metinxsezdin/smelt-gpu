#!/usr/bin/env python3
"""Batch cap15 (vendor captures only): A = varying programs on a LINEAR RGBA8 target with their optimal (compressed) twins,
B = the shape of target #4 still refused (mat4 * position from R0-R3, partial multiply, three colour outputs, BGRA8).
Same shell as gencap8 (imported). Fit in CAPDIR, held-out in CAPDIR/blind.   usage: gencap15.py CAPDIR [--push-from DIR] [--list]
Our own GLSL only. The vertex push block UV is not identity, so b_mvp's picture is expected to FAIL (data, not a stop).
16-bit storage for the fragment uniform: captri3 enables no device features, so it is not asked for here (mediump only).
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import frun, RUNS, f32
RUNS.clear(); g8.MAXRUNS = 30; g8.BLINDMIN = 3
C = g8.C; KV = [0.375, 0.625, 0.875, 1.0]; LIN = ' tiling=linear'


def A(n, qual, body, vals, med, lin, q, blind=False, mode='va'):
    frun(n, body, vals, q, blind, qual=qual, med=med)
    RUNS[n].update(fam='A', args='vb=1 vcomp=4' + (LIN if lin else ''), mode=mode)


for lin, s in ((1, 'lin'), (0, 'opt')):
    A('a_sm_' + s, '', 'o = v;', KV, False, lin, 'smooth highp move (b24 shape)')
    A('a_np_' + s, 'noperspective ', 'o = v;', KV, False, lin, 'noperspective move (k20 shape)')
    A('a_vu_' + s, 'noperspective ', 'o = v * p.c.x;', [f32(k * C[0]) for k in KV], False, lin, 'noperspective * c.x (k24 shape)',
      blind=(s == 'lin'))
    A('a_c_' + s, '', 'o = p.c;', C, False, lin, 'constant colour (push)')
A('a_sm_linlog', '', 'o = v;', KV, False, 1, 'fulllog of the linear smooth move', mode='log')
RUNS['a_c_lin']['vals'] = RUNS['a_c_opt']['vals'] = []
# ---- B: target #4 shape
VM = ('#version 450\nlayout(location = 0) in vec4 pos;\nlayout(push_constant) uniform U { mat4 m; vec4 a; vec4 b; } u;\n'
      'layout(location = 0) noperspective out mediump vec4 v;\nvoid main() { v = vec4(0.375, 0.625, 0.875, 1.0); gl_Position = u.m * pos; }\n')
FP = ('#version 450\nlayout(location = 0) noperspective in mediump vec4 v;\n'
      'layout(push_constant) uniform P { layout(offset = %d) mediump vec4 c; } p;\nlayout(location = 0) out mediump vec4 o;\n%s'
      'void main() { o = vec4(v.xy, v.zw * p.c.x);%s }\n')
X3 = ('layout(location = 1) out mediump vec4 o1;\nlayout(location = 2) out float o2;\n', ' o1 = vec4(0.25, 0.5, 0.75, 1.0); o2 = 0.5;')
PART = [0.375, 0.625, f32(0.875 * C[0]), f32(C[0])]


def B(n, q, vert=None, off=32, x3=False, args='', blind=False, vals=PART):
    frun(n, '', vals, q, blind)
    r = RUNS[n]
    if vert: r['vert'] = vert
    r['frag'] = FP % (off, X3[0] if x3 else '', X3[1] if x3 else '')
    r.update(fam='B', args='vb=1 vcomp=4' + args)


B('b_part', 'some channels move, the others * c.x (mediump)')
B('b_part3', 'b_part + two constant outputs (RGBA16F, R32F)', x3=True, args=' natt=3 attfmts=rgba16f,r32f')
B('b_bgra', 'b_part on a BGRA8 colour 0', args=' format=bgra8')
B('b_mvp', 'u.m * pos to gl_Position (matrix source R0-R3); picture expected wrong (UV not identity)', vert=VM, off=96,
  args=' vpush=1')
B('b_full', 'all of B together: mvp + partial + 3 outputs + BGRA8', vert=VM, off=96, x3=True,
  args=' vpush=1 natt=3 attfmts=rgba16f,r32f format=bgra8', blind=True)
B('b_bgra3', 'partial + 3 outputs + BGRA8 (no mvp)', x3=True, args=' natt=3 attfmts=rgba16f,r32f format=bgra8', blind=True)

g8.PRED = """cap15 predictions (before any run)
A1 linear and optimal twins have the same USC programs; they differ in target / PBE / 3D state words only.
A2 the per-pixel tile write of the varying programs on linear is NOT 8012686a (guess: 800076aa as mkown's linear program).
B1 b_mvp: 16 ALU groups = M1 shape with B = R0..R3 (F1), outputs slots 0-3 read temps; picture wrong (UV not identity).
B2 b_part: two f16 ALU groups for z, w only; x, y moved. b_part3 adds two constant output writes. b_bgra = b_part USC.
"""

if __name__ == '__main__':
    sys.argv[0] = 'gencap15'
    sys.exit(g8.main())
