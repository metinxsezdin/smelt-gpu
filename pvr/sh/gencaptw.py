#!/usr/bin/env python3
"""Capture batch captw (prepared 2026-12-18, NOT run): twiddle order of UNCOMPRESSED optimal textures at more sizes.
75613a7 (pvr/TEXTURE-NOTES.md): texnocomp=1 textures hold plain twiddled texels (Morton, x in bit 0), checked only at 16x16.
Same options as capfbc u_nocomp (captri19.c texnocomp=1 texhv=1 pattern=idx), va mode only: BGRA8 8x8, 32x32, 64x64 and
non-square 16x8, 8x16, 32x16, 64x16 (how the Morton interleave continues past the short side), plus RGBA16F 16x16.
Texel (x,y) = R x, G y, B (y*texw+x)&255, A ff, so a dumped word gives its own (x,y); SKIP if the extension is not exposed.
usage: gencaptw.py OUT   (OUT must not exist; compiles SPIR-V with the NDK glslc and captri with NDK clang)
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G
import gencapst as S
import gencapmix as M

RN = 16


def idx(x, y, tw): return S.wd([x & 255, y & 255, (y * tw + x) & 255, 255])


J = []
for fmt, tw, th in (('bgra8', 8, 8), ('bgra8', 32, 32), ('bgra8', 64, 64), ('bgra8', 16, 8), ('bgra8', 8, 16),
                    ('bgra8', 32, 16), ('bgra8', 64, 16), ('rgba16f', 16, 16)):
    x = int((RN // 2 + 0.5) * tw / RN); y = int((RN // 2 + 0.5) * th / RN)
    tol = ' tol=1' if fmt == 'rgba16f' else ''
    a = 'tex=1 texfmt=%s texw=%d texh=%d texhv=1 pattern=idx check=tex size=%d pos=2 texnocomp=1%s' % (fmt, tw, th, RN, tol)
    J.append(('v_%s_%dx%d' % (fmt, tw, th), 'va', a, S.TEXF(RN, RN),
              'RESULT PASS or SKIP (extension not exposed); (%d,%d)=0x%08x%s; texel page = plain twiddled idx words (Morton, x bit 0)' %
              (RN // 2, RN // 2, idx(x, y, tw), ' (+-1)' if tol else '')))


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
    h = M.finish(out, ['%s %s %s dir=tex/%s' % (n, m, a, n) for n, m, a, fr, p in J], ['%s %s' % (n, p) for n, m, a, fr, p in J], 'captw graphics (gencaptw.py)')
    print('%d runs, %d failures, pred sha256 %s' % (len(J), bad, h)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
