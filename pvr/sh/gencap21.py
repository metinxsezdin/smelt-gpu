#!/usr/bin/env python3
"""Capture batch 21: pass shapes (M0-NOTES 6) on linear targets (what iDroid renders into) and at full screen
1080x2410, one non-square non-power-of-two size (100x36), optimal 1080x2410, and shape D with stores (one-group vs
the fixed wide end-of-tile program above 4 words). fulllog "log" mode, captri4. usage: gencap21.py OUTDIR [--spv]
Small runs first, the six 1080x2410 runs (large logs) last. Blind runs (BLIND) are moved to OUTDIR/blind after the
batch and opened only after the rules are frozen (commit named in ATTACH-NOTES).
Refuses an OUTDIR that already holds out/, runs.txt or jobs.txt.
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G
from gentex import K

V4 = G.V4
O3 = [(0, 'vec4'), (1, 'vec4'), (2, 'float')]
O2 = [(0, 'vec4'), (1, 'vec4')]
FA = G.frag(O2, 'o = p.c; o1 = %s;' % V4)
FB = G.frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4)
SH = {
    'single': ('', G.FRAG_PC),
    'A': ('natt=2 attfmts=rgba16f format=bgra8 trmask=2', FA),
    'B': ('natt=3 attfmts=rgba16f,r32f format=bgra8 trmask=6 ldmask=1 pos=2', FB),
    'C': ('fmt0=rgba16f natt=2 attfmts=rgba16f trmask=2 ldmask=1 pos=2 nocheck=1', FA),
}
BLIND = {'B_lin_64', 'A_lin_100x36', 'C_lin_64', 'B_opt_100x36', 'D_allst_32', 'A_lin_1080x2410'}
J = []
def run(name, args, fr): J.append((name, args + ' colour=0x%08x' % K, fr))
def sz(s): return 'size=%d' % s if isinstance(s, int) else 'width=%d height=%d' % s
def nm(s): return str(s) if isinstance(s, int) else '%dx%d' % s
for sh in ('single', 'B', 'A', 'C'):
    for s in (32, 64, (100, 36)):
        run('%s_lin_%s' % (sh, nm(s)), ('%s tiling=linear %s' % (SH[sh][0], sz(s))).strip(), SH[sh][1])
for sh in ('B', 'A'):
    run('%s_opt_100x36' % sh, '%s %s' % (SH[sh][0], sz((100, 36))), SH[sh][1])
DA = 'fmt0=rgba16f natt=3 attfmts=rgba16f,r32f nocheck=1 size=32'
run('D_c1st_32', DA + ' trmask=4', FB)   # c0 and c1 (RGBA16F) stored, R32F memoryless: two groups, 5 words
run('D_allst_32', DA + ' trmask=0', FB)  # all three stored
for sh in ('single', 'B', 'A', 'C'):
    run('%s_lin_1080x2410' % sh, ('%s tiling=linear %s' % (SH[sh][0], sz((1080, 2410)))).strip(), SH[sh][1])
for sh in ('single', 'B'):
    run('%s_opt_1080x2410' % sh, ('%s %s' % (SH[sh][0], sz((1080, 2410)))).strip(), SH[sh][1])


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    out = os.path.abspath(a[0])
    for f in ('out', 'runs.txt', 'jobs.txt'):
        if os.path.exists(os.path.join(out, f)):
            print('refused: %s already holds %s' % (out, f)); return 1
    import subprocess
    td = os.path.join(out, 'push', 'tex')
    os.makedirs(td); bad = 0
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'plan.txt'), 'w') as p:
        for n, args, fr in J:
            d = os.path.join(td, n); os.makedirs(d)
            for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', fr, 'frag')):
                open(os.path.join(d, fn), 'w').write(src)
                if '--spv' in a:
                    q = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
                    bad += q.returncode != 0
            j.write('%s log %s dir=tex/%s\n' % (n, args, n))
            p.write('%s %s\n' % (n, 'blind' if n in BLIND else 'fit'))
    print('%d runs (%d blind), %d compile failures' % (len(J), len(BLIND), bad)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
