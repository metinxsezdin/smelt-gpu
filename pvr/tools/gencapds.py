#!/usr/bin/env python3
"""Capture batch capds1 (prepared 2026-12-19, NOT run): depth attachment baseline (depth=0 vs depth=1).
shadow4/5 hit frequent bridge-depth-stencil refusals. captri19.c already supports depth=1 (cleared to 1.0, LESS, write on).
4 va jobs: 32x32 and 64x64 x (depth=0, depth=1).
usage: gencapds.py OUT   (OUT must not exist; compiles SPIR-V with NDK glslc and captri with NDK clang)
"""
import os, sys
SH = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'sh'); sys.path.insert(0, SH)
import gencap10 as G
import gencapmix as M

FLAT_FRAG = """#version 450
layout(location = 0) out vec4 o;
void main() { o = vec4(1.0, 0.0, 0.0, 1.0); }
"""

J = []
for sz in (32, 64):
    for dep, tag in ((0, 'nodep'), (1, 'dep')):
        a = 'size=%d pos=2 depth=%d' % (sz, dep)
        J.append(('ds_%d_%s' % (sz, tag), 'va', a, FLAT_FRAG,
                  'RESULT PASS; depth=%d at %dx%d' % (dep, sz, sz)))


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
        'capds1 depth attachment (gencapds.py)',
    )
    readme = os.path.join(out, 'README.txt')
    open(readme, 'w').write(
        'capds1 (prepared by pvr/tools/gencapds.py, NOT run). 4 captri19 va jobs: depth=0 vs depth=1 (32x32, 64x64).\n'
        'Check: python3 pvr/sh/runcap.py $PVRSP/capds1 --list   Expected run ~1 min (4 draws), phone lock 30.\n'
        'Run (coordinator only, one line, no script):\n'
        '  S=/Users/ecemnurerdem/idroid-build/PHONE-STOP; H=/Users/ecemnurerdem/idroid-build/phonelock.sh; export ANDROID_SERIAL=172.19.5.82:5555; PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17; \\\n'
        '  [ ! -e $S ] && $H take capds1 30 && [ "$(adb shell \'ps -A | grep -c libikernel\' </dev/null | tr -d \'\\r\')" = 0 ] && \\\n'
        '  (cd /Users/ecemnurerdem/pixel10-powervr-driver && python3 pvr/sh/runcap.py $PVRSP/capds1 --phone /data/local/tmp/smeltcapds1 </dev/null); $H release capds1\n'
    )
    print('%d runs, %d failures, pred sha256 %s' % (len(J), bad, h))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
