#!/usr/bin/env python3
"""Capture batch 24 (4 runs): does the end-of-tile word B of an R32F stored at tile offset 4 carry bit 11 (0x0800 in the
high half)? cap21 D_allst_32 (log mode, no copy) has 6c20019c; cap14 e01_h_h_r (va mode, copy of colour 2) has 6420019c.
Same attachments (RGBA16F, RGBA16F, R32F, all stored), 32x32. The four runs cross capture mode (va / log) with the copy
(readatt=2 / nocheck). Predictions are in ATTACH-NOTES 14 before the run. usage: gencap24.py OUTDIR [--spv]
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G
from gentex import K

FB = G.frag([(0, 'vec4'), (1, 'vec4'), (2, 'float')], 'o = p.c; o1 = %s; o2 = 0.75;' % G.V4)
D = 'fmt0=rgba16f natt=3 attfmts=rgba16f,r32f trmask=0 size=32 colour=0x%08x' % K
J = [('k1_log_copy', 'log', D + ' readatt=2 expect=0x3f400000'),
     ('k2_va_copy', 'va', D + ' readatt=2 expect=0x3f400000'),
     ('k3_log_nocopy', 'log', D + ' nocheck=1'),
     ('k4_va_nocopy', 'va', D + ' nocheck=1')]


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    out = os.path.abspath(a[0])
    if os.path.exists(out):
        print('refused: %s exists' % out); return 1
    import subprocess
    bad = 0
    for n, mode, args in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', FB, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            if '--spv' in a:
                q = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
                bad += q.returncode != 0
    with open(os.path.join(out, 'jobs.txt'), 'w') as j:
        for n, mode, args in J: j.write('%s %s %s dir=tex/%s\n' % (n, mode, args, n))
    print('%d runs, %d compile failures' % (len(J), bad)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
