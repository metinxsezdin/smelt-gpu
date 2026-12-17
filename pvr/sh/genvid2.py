#!/usr/bin/env python3
"""Batch vid2 (prepared, NOT run; 2 vendor captures, both held out): the fields of the vid4 and/select groups.
vid4 (TARGET4-NOTES 16) fitted on vid_sel + xvid_sel, no held-out test: and = 3-word 0x78 group, bit 18 follows its
position (second and of the program, probably the destination); K = 1 -> bit 42, K = 2 -> bits 8, 29, 34, 40.
  vid_k48   vid_sel with K = 4 and K = 8 (same layout, same arms)          -> separates the K field from the form bits
  vid_uarm  the census shape: K = 1, 2, arms from a uniform -> select source registers
captri = captri6 from iw20 (sha 593a1f7f). usage: genvid2.py CAPDIR --push-from SP/iw20/push [--list]
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
import genvid as gv
from gencap8 import RUNS
RUNS.clear(); g8.MAXRUNS = 2; g8.BLINDMIN = 0
K48 = gv.SEL.replace('& 1)', '& 4)').replace('& 2)', '& 8)')
# ids 0, 1, 2 have no bit 2 / bit 3 set, so the triangle changes: use id + 4 * (id & 1) + 6 * (id & 2) ... keep it simple:
K48 = ('  int i = gl_VertexIndex * 4;\n' + gv.SEL.replace('gl_VertexIndex & 1', 'i & 4').replace('gl_VertexIndex & 2', 'i & 8'))
gv.run('vid_k48', K48, '0.25', 'K = 4 / 8 (id * 4 first)', blind=True)
# census shape exactly: K = 1 and 2, arms from a uniform. captri6 ubo=1 (needs vb=1; the position attribute is declared
# and unused): float 16 of the buffer = SO.x = 0.5 (vm=1), so the arms give the same centred triangle -> 40404040.
UB = ('layout(location = 0) in vec4 pos;\nlayout(set = 0, binding = 3) uniform U { layout(offset = 64) vec4 a; } u;\n')
UARM = ('  float x = ((gl_VertexIndex & 1) == 0 ? -u.a.x : u.a.x) + ((gl_VertexIndex & 2) == 0 ? 0.0 : u.a.x);\n'
        '  float y = (gl_VertexIndex & 2) == 0 ? 0.5 : -0.5;\n')
gv.run('vid_uarm', UARM, '0.25', 'census shape: K = 1, 2, arms from a uniform (u.a.x = 0.5)', blind=True)
RUNS['vid_uarm']['vert'] = RUNS['vid_uarm']['vert'].replace('#version 450\n', '#version 450\n' + UB)
RUNS['vid_uarm']['args'] = 'vb=1 vcomp=4 vm=1 ubo=1'
g8.PRED = """vid2 predictions (written before any run; both runs held out)
Q1 vid_k48: the and groups keep word 2 9a008258 and all bits except the K field; K = 4 and K = 8 differ from K = 1 / 2
   only in bits 8, 29, 34, 40, 42 and at most two bits beside them; a multiply/shift group for id * 4 comes first.
Q2 (vid_uarm, arms -u.a.x / u.a.x / 0.0 from the uniform buffer): the two and groups equal vid_sel's word for word.
Pictures: both PASS 40404040 (the same centred triangle).
"""
if __name__ == '__main__':
    sys.argv[0] = 'genvid2'
    rc = g8.main()
    import glob, shutil
    for d in glob.glob(os.path.join(sys.argv[1], '**', 'c8', '*'), recursive=True):
        for ext in ('', '.spv'):
            if os.path.exists(os.path.join(d, 'tri_vb.vert' + ext)):
                shutil.copy2(os.path.join(d, 'tri_vb.vert' + ext), os.path.join(d, 'tri.vert' + ext))
    sys.exit(rc)
