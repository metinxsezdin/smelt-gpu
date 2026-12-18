#!/usr/bin/env python3
"""Capture batch capmix3 (prepared 2026-12-18, NOT run): the two refusals left by commit 149083a (pvr/DRAWS-NOTES.md
2026-12-18). push/captri = pvr/captri19.c (new texhv=1, pattern=idx). One folder, 16 graphics va jobs.
  t  optimal BGRA8 texture (pattern=idx: texel (x,y) = R x, G y, B (y*texw+x)&255, A ff) drawn into a target of another
     size, so texture-size vs target-size bits separate (0xec table word 1 bit 31, entry +0xc bit 15):
     16x16 tex into 8/16/32 targets, 8x8 and 32x32 tex into a 16x16 target, plus 8in8 / 32in32. texhv=1 puts the texture
     in a host-visible type so its texel pages are in .va.ta3d (capmix2 c_tex_* chose type 0 DEVICE_LOCAL only: flags
     0x1, NOREAD (6.33)). t_16in32_dl = t_16in32 with texhv=0 (does the memory type change the descriptor?).
     (vcomp2's NOREAD 0x8000023000/24000 are driver heaps with flags 0x303, in every capture; its texhv page was dumped.)
  s  10-bit c0 (A2R10G10B10 / A2B10G10R10) store: 1-target, 2-target (c1 RGBA16F), and the capmix2 3-target pass at 64x48
usage: gencapmix3.py OUT   (OUT must not exist; compiles SPIR-V with the NDK glslc and captri with NDK clang)
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G
import gencapst as S
import gencapfmt as F
import gencapmix as M


def idx(x, y, tw): return S.wd([x & 255, y & 255, (y * tw + x) & 255, 255])


J = []  # (name, mode, args, frag, prediction)
for tn, rn, hv in ((16, 32, 1), (16, 8, 1), (16, 16, 1), (8, 16, 1), (32, 16, 1), (8, 8, 1), (32, 32, 1), (16, 32, 0)):
    x = int((rn // 2 + 0.5) * tn / rn)  # texel sampled by target pixel rn/2 (nearest, centre)
    J.append(('t_%din%d%s' % (tn, rn, '' if hv else '_dl'), 'va',
              'tex=1 texfmt=bgra8 texw=%d texh=%d texhv=%d pattern=idx check=tex size=%d pos=2' % (tn, tn, hv, rn), S.TEXF(rn, rn),
              'RESULT PASS; pixel (x,y) = texel(floor((x+.5)*%d/%d)); (%d,%d)=0x%08x; %s' % (tn, rn, rn // 2, rn // 2, idx(x, x, tn),
              'TEXIMAGE type with HOST_VISIBLE, texel pages in .va.ta3d' if hv else 'TEXIMAGE type 0 flags 0x1 (texture NOREAD)')))
B2 = 'natt=2 attfmts=rgba16f'
F2 = G.frag([(0, 'vec4'), (1, 'vec4')], 'o = p.c; o1 = p.c;')
for f in ('a2r10', 'a2b10'):
    base, p = M.FMT10[f], 'RESULT PASS; c0 ' + M.FMT10[f + 'p']
    J.append(('s1_%s' % f, 'va', base, F.FV, p))
    J.append(('s2_%s' % f, 'va', base + ' ' + B2, F2, p))
    J.append(('s3_%s_64x48' % f, 'va', base.replace('size=32', 'width=64 height=48') + ' ' + M.B3, M.F3, p))


def main():
    if len(sys.argv) != 2: print(__doc__); return 1
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    bad = 0
    for n, m, args, fr, p in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', fr, 'frag')):
            open(os.path.join(d, fn), 'w').write(src); bad += M.glslc(os.path.join(d, fn), st)
    bad += M.tool('captri19.c', os.path.join(out, 'push', 'captri'))
    h = M.finish(out, ['%s %s %s dir=tex/%s' % (n, m, a, n) for n, m, a, fr, p in J], ['%s %s' % (n, p) for n, m, a, fr, p in J], 'capmix3 graphics (gencapmix3.py)')
    print('%d runs, %d failures, pred sha256 %s' % (len(J), bad, h)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
