#!/usr/bin/env python3
"""Capture batch capfbc2 (prepared 2026-12-18, NOT run): staging -> FBC copy of NON-SQUARE optimal textures.
capfbc proved the FBC upload only square (BGRA8 8/16/32, RGBA16F 16); captw proved the non-square stream/source fields with
a PLAIN destination. Open for FBC: FBCDC entry 1 word 1 bit 31 (set at 16,32, clear at 8: W, H or area?), the FBC
destination words, and whether anything else changes. Jobs = capfbc v_* options (captri19 texhv=1 pattern=idx, compression
left on), va mode only: BGRA8 16x8, 8x16, 32x16, 16x32, 64x16, 16x64, 64x64, RGBA16F 32x16.
usage: gencapfbc2.py OUT   (OUT must not exist; compiles SPIR-V with the NDK glslc and captri with NDK clang)
"""
import os, sys
SH = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'sh'); sys.path.insert(0, SH)
import gencap10 as G
import gencapst as S
import gencapmix as M

RN = 16


def idx(x, y, tw): return S.wd([x & 255, y & 255, (y * tw + x) & 255, 255])


J = []
for fmt, tw, th in (('bgra8', 16, 8), ('bgra8', 8, 16), ('bgra8', 32, 16), ('bgra8', 16, 32), ('bgra8', 64, 16),
                    ('bgra8', 16, 64), ('bgra8', 64, 64), ('rgba16f', 32, 16)):
    x = int((RN // 2 + 0.5) * tw / RN); y = int((RN // 2 + 0.5) * th / RN)
    tol = ' tol=1' if fmt == 'rgba16f' else ''
    a = 'tex=1 texfmt=%s texw=%d texh=%d texhv=1 pattern=idx check=tex size=%d pos=2%s' % (fmt, tw, th, RN, tol)
    J.append(('v_%s_%dx%d' % (fmt, tw, th), 'va', a, S.TEXF(RN, RN),
              'RESULT PASS; (%d,%d)=0x%08x%s; va.pre holds the transfer stream, FBCDC entry 1 at 0xec00000010' %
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
    h = M.finish(out, ['%s %s %s dir=tex/%s' % (n, m, a, n) for n, m, a, fr, p in J], ['%s %s' % (n, p) for n, m, a, fr, p in J], 'capfbc2 graphics (gencapfbc2.py)')
    print('%d runs, %d failures, pred sha256 %s' % (len(J), bad, h)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
