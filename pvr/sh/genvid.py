#!/usr/bin/env python3
"""Batch vid4 (prepared, NOT run; vendor captures, own GLSL only): vertex_id in integer ALU, the census shape.
Census (2026-12-17): 19.1 % of binds use the vertex id only as ((id & K) == 0 ? a : b) feeding float adds/muls
(K = 1, 2). No vertex capture has an integer and-with-literal on a 32-bit register (ir24 xr_and failed), an integer
compare or a select. Every run draws captri's centred triangle (-0.5, 0.5) (0.5, 0.5) (0, -0.5) from the id alone, no
vertex buffer, so the picture is checked as usual; colour v = 0.25 everywhere.
  vid_sel   x = sel(id & 1) + sel(id & 2), y = sel(id & 2), compare == 0      (fit; the census shape)
  vid_u2f   vid_sel + v.x = float(uint(id) >> 8) + 0.25                       (fit; u2f vs i2f bit, FINDINGS q c)
  vid_iid   vid_sel + v.x = float(id >> 8) + float(gl_InstanceIndex) + 0.25   (fit; two ids, FINDINGS q b)
  xvid_sel  vid_sel with != compares and the terms swapped                    (BLIND)
captri = captri6 from iw20 (sha 593a1f7f): use --push-from SP/iw20/push.
usage: genvid.py CAPDIR --push-from SP/iw20/push [--list]
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import RUNS, FMOVE, unorm8, word, Fraction as F
RUNS.clear(); g8.MAXRUNS = 4; g8.BLINDMIN = 1
Q = F(1, 4)
SEL = ('  float x = ((gl_VertexIndex & 1) == 0 ? -0.5 : 0.5) + ((gl_VertexIndex & 2) == 0 ? 0.0 : 0.5);\n'
       '  float y = (gl_VertexIndex & 2) == 0 ? 0.5 : -0.5;\n')
XSEL = ('  float x = ((gl_VertexIndex & 2) != 0 ? 0.5 : 0.0) + ((gl_VertexIndex & 1) != 0 ? 0.5 : -0.5);\n'
        '  float y = (gl_VertexIndex & 2) != 0 ? -0.5 : 0.5;\n')


def run(n, sel, vx, q, blind=False):
    vert = ('#version 450\nlayout(location = 0) out vec4 v;\nvoid main() {\n' + sel +
            '  v = vec4(%s, 0.25, 0.25, 0.25);\n  gl_Position = vec4(x, y, 0.5, 1.0);\n}\n' % vx)
    RUNS[n] = dict(fam='VID', blind=blind, args='vcomp=4', q=q, exp=word([unorm8(Q)] * 4), tol=1, vert=vert, frag=FMOVE,
                   comps=[], vals=[.25] * 4)


run('vid_sel', SEL, '0.25', 'id & K == 0 selects (census shape)')
run('vid_u2f', SEL, 'float(uint(gl_VertexIndex) >> 8u) + 0.25', 'u2f of the id')
run('vid_iid', SEL, 'float(gl_VertexIndex >> 8) + float(gl_InstanceIndex) + 0.25', 'vertex id and instance id together')
run('xvid_sel', XSEL, '0.25', '!= compares, terms swapped', blind=True)

g8.PRED = """vid4 predictions (written before any run)
D1 vid_sel/xvid_sel: vertex PDS f0002301 fc00281a, data ctrl 80000001 (id in unified register 0, as v14); no
   conversion group for the id; and-with-literal + integer compare + float select groups (forms unknown), then the
   position adds and output groups. xvid_sel: the same group kinds, compare condition bits differ.
D2 vid_u2f: one ca8-family conversion group from register 0 (u2f differs from v14's cac80340 in one format bit).
D3 vid_iid: PDS f0002301 f0002b01 fc00401a with data 00000001 / 80000042 (as v15); two conversion groups, one reading
   register 0 (vertex id) and one register 1 (instance id): splits v15's bits 9 / 18.
All pictures PASS 40404040 on the centred triangle.
Not covered: firstInstance (needs a captri option for firstInstance/instanceCount).
"""

if __name__ == '__main__':
    sys.argv[0] = 'genvid'
    rc = g8.main()
    # no vertex buffer: captri loads tri.vert, gencap8 writes tri_vb.vert
    import glob, shutil
    for d in glob.glob(os.path.join(sys.argv[1], '**', 'c8', '*'), recursive=True) + glob.glob(os.path.join(sys.argv[1], 'push', 'c8', '*')):
        for ext in ('', '.spv'):
            if os.path.exists(os.path.join(d, 'tri_vb.vert' + ext)):
                shutil.copy2(os.path.join(d, 'tri_vb.vert' + ext), os.path.join(d, 'tri.vert' + ext))
    sys.exit(rc)
