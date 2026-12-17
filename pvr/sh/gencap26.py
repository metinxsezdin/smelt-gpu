#!/usr/bin/env python3
"""Capture batch 26 (prepared): iOS shape B (BGRA8 load + memoryless RGBA16F + memoryless R32F) with several draws and
2-3 pipelines, fulllog "log" mode, captri19 (pvr/captri19.c: pipes=, draws up to 64). 6 fit + 4 blind (BLIND: moved to
OUTDIR/blind after the batch, scored once after the rules are frozen). One fit and one blind run at 780x1740.
Pipelines differ only in the fragment shader (constants written to colour 1 and 2). Above 2 draws there is no copy
check (nocheck=1); the picture is not the point, the command words are.
Predictions: ATTACH-NOTES 16, frozen before the run. usage: gencap26.py OUTDIR [--spv]
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G
from gentex import K

O3 = [(0, 'vec4'), (1, 'vec4'), (2, 'float')]
FR = [G.frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % G.V4),
      G.frag(O3, 'o = p.c; o1 = vec4(0.5, 0.25, 0.125, 1.0); o2 = 0.25;'),
      G.frag(O3, 'o = p.c; o1 = vec4(1.0, 0.0, 0.5, 0.5); o2 = 0.5;')]
B = 'natt=3 attfmts=rgba16f,r32f format=bgra8 trmask=6 ldmask=1 pos=2'
def sz(s): return 'size=%d' % s if isinstance(s, int) else 'width=%d height=%d' % s
def nm(s): return str(s) if isinstance(s, int) else '%dx%d' % s
RUNS = [  # (draws, pipes, size, blind)
    (2, 1, 32, 0), (2, 2, 32, 0), (3, 3, 32, 0), (8, 2, 32, 0), (6, 3, 64, 0), (4, 2, (780, 1740), 0),
    (5, 3, 32, 1), (16, 2, 128, 1), (3, 2, (100, 36), 1), (12, 3, (780, 1740), 1)]
J = []
for d, p, s, bl in RUNS:
    n = 'B_d%d_p%d_%s' % (d, p, nm(s))
    a = '%s draws=%d %s %s colour=0x%08x' % (B, d, 'pipes=%d' % p if p > 1 else '', sz(s), K)
    if d > 2: a += ' nocheck=1'
    J.append((n, ' '.join(a.split()), p, bl))


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    out = os.path.abspath(a[0])
    if os.path.exists(out):
        print('refused: %s exists' % out); return 1
    import subprocess
    bad = 0
    for n, args, p, bl in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        files = [('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', FR[0], 'frag')] + [('tri_p%d.frag' % k, FR[k], 'frag') for k in range(1, p)]
        for fn, src, st in files:
            open(os.path.join(d, fn), 'w').write(src)
            if '--spv' in a:
                q = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
                bad += q.returncode != 0
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'plan.txt'), 'w') as pl:
        for n, args, p, bl in J:
            j.write('%s log %s dir=tex/%s\n' % (n, args, n))
            pl.write('%s %s\n' % (n, 'blind' if bl else 'fit'))
    print('%d runs (%d blind), %d compile failures' % (len(J), sum(x[3] for x in J), bad)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
