#!/usr/bin/env python3
"""Capture batch 28 (prepared, NOT run): RGBA16F colour 0, optimal, at the run1 sizes (census: 390x102 806 passes,
92x20 435, 832x1792 252), with load and with clear. The size rule and the load path are independent, so 4 runs:
  s1_390x102_ld   load, one full-screen draw (every pixel written, so the loaded contents do not matter)
  s2_92x20_clr    clear only, clear 0.1,0.5,2.5,-1
  s3_832x1792_ld  load, one full-screen draw
  s4_832x1792_clr clear only
va mode, captri19 half=1 (pictures checked to the half ULP). Predictions (plan.txt, written before the run): the RGBA8
size rule (desc.rs Layout::vendor, size.rs) with 8 bytes per pixel in place of 4 wherever the pixel size enters:
  image_size = page(Wp*Hp*8) + page(Wp*Hp*8/256)   (FBC header doubled: a prediction, not seen above 32x32)
  spm = 0x800036f000 + image_size;  SPM state +0x28 = spm low 32 bits;  partial-render size = page(Wp*Hp*8)
  image state +0 = 0xf80e0299, FBC word 0x8a041c00, SPM state +0x10 = 0x200 (as 32x32)
  image state size fields (W-1, H-1) as RGBA8 (not pixel-size dependent).
usage: gencap28.py OUTDIR [--spv]
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G

FR = G.frag([(0, 'vec4')], 'o = p.c;')
B = 'fmt0=rgba16f natt=1 half=1'
J = [
    ('s1_390x102_ld', 390, 102, B + ' width=390 height=102 ldmask=1 pos=2 fcol=1.5,-0.25,0.5,1'),
    ('s2_92x20_clr', 92, 20, B + ' width=92 height=20 clear=1 fclr=0.1,0.5,2.5,-1'),
    ('s3_832x1792_ld', 832, 1792, B + ' width=832 height=1792 ldmask=1 pos=2 fcol=0.25,0.75,-2,1'),
    ('s4_832x1792_clr', 832, 1792, B + ' width=832 height=1792 clear=1 fclr=0.1,0.5,2.5,-1'),
]
page = lambda x: (x + 0xfff) & ~0xfff
p2 = lambda v: 1 << (v - 1).bit_length()


def predict(w, h):
    wp, hp = p2(w), p2(h)
    img = page(wp * hp * 8) + page(wp * hp * 8 // 256)
    spm = 0x800036f000 + img
    return 'image_size %#x spm %#x spm_state_28 %08x pr_size %#x img0 f80e0299 fbc 8a041c00 spm_state_10 00000200' % (
        img, spm, spm & 0xffffffff, page(wp * hp * 8))


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    out = os.path.abspath(a[0])
    if os.path.exists(out):
        print('refused: %s exists' % out); return 1
    import subprocess
    bad = 0
    for n, w, h, args in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', FR, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            if '--spv' in a:
                q = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
                bad += q.returncode != 0
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'plan.txt'), 'w') as pl:
        for n, w, h, args in J:
            j.write('%s va %s dir=tex/%s\n' % (n, args, n))
            pl.write('%s fit predict: %s\n' % (n, predict(w, h)))
    print('%d runs, %d compile failures' % (len(J), bad)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
