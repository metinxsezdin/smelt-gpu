#!/usr/bin/env python3
"""Capture batch capdc1 (prepared 2026-12-18, NOT run): the two iOS pass shapes Smelt hybrid still refuses after be5d888.
captri19 (no new option: dcmask already exists), va mode, whole-target draw (pos=2), store on.
  d  colour 0 loadOp DONT_CARE (dcmask=1), RGBA8 (MTLPixelFormat 70, displayPresent) and BGRA8 (80), 32x32 64x48 780x1740
  t  2 colour attachments as iOS (variable_blur_clamp_downsample: c0 BGRA8 80 + c1 RGBA16F 115), c0 CLEAR, 3 sizes
DONT_CARE leaves contents undefined; the draw covers and overwrites every checked pixel, so RESULT PASS is still expected.
usage: gencapdc.py OUTDIR   (OUTDIR must not exist; compiles the SPIR-V with the NDK glslc)
"""
import hashlib, os, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G

FV = G.frag([(0, 'vec4')], 'o = p.c;')
F2 = G.frag([(0, 'vec4'), (1, 'vec4')], 'o = p.c; o1 = p.c;')
SIZES = ((32, 32), (64, 48), (780, 1740))
J = []  # (name, args, frag, prediction)
for fmt in ('rgba8', 'bgra8'):
    for w, h in SIZES:
        J.append(('d_dc_%s_%dx%d' % (fmt, w, h), 'format=%s dcmask=1 width=%d height=%d pos=2 colour=0xff3060a0' % (fmt, w, h), FV,
                  'every pixel 0xff3060a0 (R,G,B,A bytes)'))
for w, h in SIZES:
    J.append(('t_2att_%dx%d' % (w, h), 'format=bgra8 natt=2 attfmts=rgba16f width=%d height=%d pos=2 colour=0xff3060a0' % (w, h), F2,
              'c0 every pixel 0xff3060a0 (R,G,B,A bytes)'))


def main():
    if len(sys.argv) != 2: print(__doc__); return 1
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    bad = 0
    for n, args, fr, p in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', fr, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            q = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
            if q.returncode: bad += 1; print('COMPILE FAIL', n, fn, q.stderr.strip())
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'pred.txt'), 'w') as pl:
        j.write('# capdc1: c0 DONT_CARE + 2-attachment iOS layout (pvr/sh/gencapdc.py)\n')
        for n, args, fr, p in J:
            j.write('%s va %s dir=tex/%s\n' % (n, args, n)); pl.write('%s RESULT PASS; %s\n' % (n, p))
    h = hashlib.sha256(open(os.path.join(out, 'pred.txt'), 'rb').read()).hexdigest()
    open(os.path.join(out, 'pred.sha256'), 'w').write('%s  pred.txt\n' % h)
    print('%d runs, %d compile failures, pred sha256 %s' % (len(J), bad, h)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
