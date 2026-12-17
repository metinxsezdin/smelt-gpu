#!/usr/bin/env python3
"""Capture batch 30 (prepared, NOT run): the RGBA16F 32x32 clear + draw in fulllog "log" mode, so that the commands
(TA, 3D, and the TDM copy that reads the picture back) are captured; cap27 was va mode, which has the TDM stream
(0x8000398000: +0x84 002d2100, RGBA8 002da100) but not the TDM command. Two runs, pictures checked (captri19 half=1):
  t1_opt  optimal, clear 0.1,0.5,2.5,-1, one draw (pos=0, part of the target) 1.5,-0.25,0.5,1
  t2_lin  the same, linear target
Frozen predictions (plan.txt): 3D pass words = passes::pass_job with [Rgba16f Clear] (tile words 2, clear DMA 2
words: PDS +0x88 90000002, clear words R|G<<16, B|A<<16 in half); TDM command as RGBA8 except the words that carry
bytes per pixel or the format (prediction: row pitch doubled, format field as the stream's +0x84 bit 15 cleared);
TDM stream +0x84 002d2100 (as cap27 h2/h3). Pictures: outside 2e66 3800 4100 bc00, inside 3e00 b400 3800 3c00.
usage: gencap30.py OUTDIR [--spv]
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G

FR = G.frag([(0, 'vec4')], 'o = p.c;')
B = 'fmt0=rgba16f natt=1 half=1 size=32 pos=0 fclr=0.1,0.5,2.5,-1 fcol=1.5,-0.25,0.5,1'
J = [('t1_opt', B), ('t2_lin', B + ' tiling=linear')]
PRED = ('3D pass words = passes::pass_job([Rgba16f Clear]); PDS +0x88 90000002; clear words 38002e66 bc004100; '
        'TDM stream +0x84 002d2100; TDM command: RGBA8 words except row pitch doubled; picture outside 2e66 3800 4100 bc00, '
        'inside 3e00 b400 3800 3c00')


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
            j.write('%s log %s dir=tex/%s\n' % (n, args, n))
            pl.write('%s fit predict: %s\n' % (n, PRED))
    print('%d runs, %d compile failures' % (len(J), bad)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
