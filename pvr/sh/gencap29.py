#!/usr/bin/env python3
"""Capture batch 29 (prepared, NOT run): RGBA16F colour 0, two runs, captri19 half=1, va mode.
  f1_102x222_clr  clear only at 102x222 (iOS: 47 colour-0 passes). Padded 128x256 x 8 bytes = 0x40000 separates the FBC
                  entry 0 rules: padded bytes >> 16 (min 1) gives +4, size.rs fbc_units gives +0x10.
  l1_32_pre       a real load test at 32x32: a clear-only pass stores 0.1,0.5,2.5,-1 (captri fpre, own submit), then the
                  load pass draws the pos=0 triangle (part of the target) with 1.5,-0.25,0.5,1. Outside the triangle the
                  loaded halves must survive: 2e66 3800 4100 bc00; inside 3e00 b400 3800 3c00.
No third run: nothing known would settle the PDS words +0x34/+0x88. Predictions in plan.txt, frozen before the run.
usage: gencap29.py OUTDIR [--spv]
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G

FR = G.frag([(0, 'vec4')], 'o = p.c;')
B = 'fmt0=rgba16f natt=1 half=1'
J = [
    ('f1_102x222_clr', B + ' width=102 height=222 clear=1 fclr=0.1,0.5,2.5,-1',
     'image_size 0x41000 spm 0x80003b0000 spm_state_28 003b0000 img0 280e0299 fbc 8a041c00 spm_state_10 00000200 '
     'fbc_entry0 800036f4 (rule padded>>16; fbc_units would give 80003700) clear 38002e66 bc004100 picture 2e66 3800 4100 bc00'),
    ('l1_32_pre', B + ' size=32 ldmask=1 pos=0 fpre=0.1,0.5,2.5,-1 fcol=1.5,-0.25,0.5,1',
     'state words as w03_h1 (image_size 0x3000 spm 0x8000372000 img0 f80e0299 fbc 8a041c00); picture: outside '
     '2e66 3800 4100 bc00 (loaded), inside 3e00 b400 3800 3c00; load pass PDS: no clear DMA for colour 0'),
]


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    out = os.path.abspath(a[0])
    if os.path.exists(out):
        print('refused: %s exists' % out); return 1
    import subprocess
    bad = 0
    for n, args, _ in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', FR, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            if '--spv' in a:
                q = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
                bad += q.returncode != 0
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'plan.txt'), 'w') as pl:
        for n, args, pr in J:
            j.write('%s va %s dir=tex/%s\n' % (n, args, n))
            pl.write('%s fit predict: %s\n' % (n, pr))
    print('%d runs, %d compile failures' % (len(J), bad)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
