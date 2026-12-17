#!/usr/bin/env python3
"""Capture batch 27 (prepared, NOT run): RGBA16F colour 0 as a single target, pictures checked (captri19 half=1).
va mode (vadump: image state, FBC word, end-of-tile, PDS), 32x32. Four runs, all fit (no blind: few runs, gaps).
Expected pictures from half arithmetic (captri19 f2h: float result rounded to nearest-even half once per draw, no clamp):
  h1_clr    clear only, clear value outside 0..1:   fclr 0.1,0.5,2.5,-1      -> 2e66 3800 4100 bc00 everywhere
  h2_oor    one draw, constant colour outside 0..1: fcol 1.5,-0.25,65504,0.333 -> 3e00 b400 7bff 3554 inside,
            clear 0,0,0x40/255,1 -> 0000 0000 2c04 3c00 outside
  h3_lin    linear target (vendor may refuse a linear RGBA16F attachment: FAIL lacks features = data), fcol 0.5,0.25,0.125,1
            -> 3800 3400 3000 3c00
  h4_blend  two draws, src-over blend, second colour outside 0..1: fcol 0.2,0.4,0.6,1 then fcol2 1.5,0.5,-0.5,0.5:
            rgb = s*0.5 + d*0.5 of the rounded first result, a = 0.5 + 1*(1-0.5) -> per-channel halves, tol 1 ulp
The default fragment shader writes the push colour (o = p.c), so float push values reach the target unchanged.
usage: gencap27.py OUTDIR [--spv]
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G

FR = G.frag([(0, 'vec4')], 'o = p.c;')
B = 'fmt0=rgba16f natt=1 half=1 size=32'
J = [
    ('h1_clr', B + ' clear=1 fclr=0.1,0.5,2.5,-1'),
    ('h2_oor', B + ' pos=2 fcol=1.5,-0.25,65504,0.333'),
    ('h3_lin', B + ' pos=2 tiling=linear fcol=0.5,0.25,0.125,1'),
    ('h4_blend', B + ' pos=2 draws=2 pos2=3 blend=1 tol=1 fcol=0.2,0.4,0.6,1 fcol2=1.5,0.5,-0.5,0.5'),
]


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    out = os.path.abspath(a[0])
    if os.path.exists(out):
        print('refused: %s exists' % out); return 1
    import subprocess
    bad = 0
    for n, args in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', FR, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            if '--spv' in a:
                q = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
                bad += q.returncode != 0
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'plan.txt'), 'w') as pl:
        for n, args in J:
            j.write('%s va %s dir=tex/%s\n' % (n, args, n))
            pl.write('%s fit\n' % n)
    print('%d runs, %d compile failures' % (len(J), bad)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
