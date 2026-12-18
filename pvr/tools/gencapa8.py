#!/usr/bin/env python3
"""Capture batch capa8 (prepared 2026-12-18, NOT run): A8Unorm texture sampling (nearest + linear, 3 sizes).
iOS home screen hits "fragment texture 3 is A8Unorm 333x179" refusal. captri19.c already supports texfmt=a8
(VK_FORMAT_R8_UNORM + default view swizzle 000r).
6 va jobs: 16x16, 64x32, 333x179 x (nearest, linear), pattern=idx texhv=1.
usage: gencapa8.py OUT   (OUT must not exist; compiles SPIR-V with NDK glslc and captri with NDK clang)
"""
import os, sys
SH = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'sh'); sys.path.insert(0, SH)
import gencap10 as G
import gencapst as S
import gencapmix as M

RN = 16


def a8_idx(x, y, tw):
    # R8 texel = x & 255, swizzle 000r -> (0, 0, 0, x & 255)
    return S.wd([0, 0, 0, x & 255])


J = []
for tw, th in ((16, 16), (64, 32), (333, 179)):
    x = int((RN // 2 + 0.5) * tw / RN)
    y = int((RN // 2 + 0.5) * th / RN)
    for filt, tag in (('nearest', 'near'), ('linear', 'lin')):
        chk = 'check=tex' if filt == 'nearest' else 'nocheck=1'
        a = 'tex=1 texfmt=a8 texw=%d texh=%d texhv=1 pattern=idx filter=%s %s size=%d pos=2' % (
            tw, th, filt, chk, RN)
        pred = (
            'RESULT PASS; (%d,%d)=0x%08x (a8 swz=000r)' % (RN // 2, RN // 2, a8_idx(x, y, tw))
            if filt == 'nearest'
            else 'RESULT PASS (nocheck=1, linear filter on pattern=idx)'
        )
        J.append(('a8_%dx%d_%s' % (tw, th, tag), 'va', a, S.TEXF(RN, RN), pred))


def main():
    if len(sys.argv) != 2:
        print(__doc__)
        return 1
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out):
        print('refused: %s exists' % out)
        return 1
    bad = 0
    for n, m, args, fr, p in J:
        d = os.path.join(out, 'push', 'tex', n)
        os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', fr, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            bad += M.glslc(os.path.join(d, fn), st)
    bad += M.tool('captri19.c', os.path.join(out, 'push', 'captri'))
    h = M.finish(
        out,
        ['%s %s %s dir=tex/%s' % (n, m, a, n) for n, m, a, fr, p in J],
        ['%s %s' % (n, p) for n, m, a, fr, p in J],
        'capa8 A8Unorm sampling (gencapa8.py)',
    )
    readme = os.path.join(out, 'README.txt')
    open(readme, 'w').write(
        'capa8 (prepared by pvr/tools/gencapa8.py, NOT run). 6 captri19 va jobs: A8Unorm (VK_FORMAT_R8_UNORM + swizzle 000r) sampling.\n'
        'Sizes: 16x16, 64x32, 333x179 (iOS home refusal size), each with filter=nearest (check=tex) and filter=linear (nocheck=1), pattern=idx texhv=1.\n'
        'Check: python3 pvr/sh/runcap.py $PVRSP/capa8 --list   Expected run ~1 min (6 draws), phone lock 30.\n'
        'Run (coordinator only, one line, no script):\n'
        '  S=/Users/ecemnurerdem/idroid-build/PHONE-STOP; H=/Users/ecemnurerdem/idroid-build/phonelock.sh; export ANDROID_SERIAL=172.19.5.82:5555; PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17; \\\n'
        '  [ ! -e $S ] && $H take capa8 30 && [ "$(adb shell \'ps -A | grep -c libikernel\' </dev/null | tr -d \'\\r\')" = 0 ] && \\\n'
        '  (cd /Users/ecemnurerdem/pixel10-powervr-driver && python3 pvr/sh/runcap.py $PVRSP/capa8 --phone /data/local/tmp/smeltcapa8 </dev/null); $H release capa8\n'
    )
    print('%d runs, %d failures, pred sha256 %s' % (len(J), bad, h))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
