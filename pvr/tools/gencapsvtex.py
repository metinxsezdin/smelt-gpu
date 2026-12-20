#!/usr/bin/env python3
"""Capture batch capsvtex (2026-12-20): 10 single-variable texture state jobs from $PVRSP/solver/jobs.txt.
usage: gencapsvtex.py OUT   (OUT must not exist)
"""
import os, sys
SH = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'sh'); sys.path.insert(0, SH)
import gencap10 as G
import gencapst as S
import gencapmix as M

J = [
    ('sv_addru_2', 'va', 'tex=1 texw=4 texh=4 pattern=grad addru=2'),
    ('sv_addru_3', 'va', 'tex=1 texw=4 texh=4 pattern=grad addru=3'),
    ('sv_addrv_1', 'va', 'tex=1 texw=4 texh=4 pattern=grad addrv=1'),
    ('sv_addrv_3', 'va', 'tex=1 texw=4 texh=4 pattern=grad addrv=3'),
    ('sv_aniso_2', 'va', 'tex=1 texw=4 texh=4 pattern=grad aniso=2'),
    ('sv_aniso_8', 'va', 'tex=1 texw=4 texh=4 pattern=grad aniso=8'),
    ('sv_maxlod_1p0', 'va', 'tex=1 texw=4 texh=4 pattern=grad maxlod=1.0'),
    ('sv_maxlod_2p0', 'va', 'tex=1 texw=4 texh=4 pattern=grad maxlod=2.0'),
    ('sv_lodbias_m1p0', 'va', 'tex=1 texw=4 texh=4 pattern=grad lodbias=-1.0'),
    ('sv_lodbias_0p5', 'va', 'tex=1 texw=4 texh=4 pattern=grad lodbias=0.5'),
]

def main():
    if len(sys.argv) != 2:
        print(__doc__); return 1
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out):
        print('refused: %s exists' % out); return 1
    bad = 0
    for n, m, a in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', S.TEXF(32, 32), 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            bad += M.glslc(os.path.join(d, fn), st)
    bad += M.tool('captri19.c', os.path.join(out, 'push', 'captri'))
    h = M.finish(
        out,
        ['%s %s %s dir=tex/%s' % (n, m, a, n) for n, m, a in J],
        ['%s RESULT PASS (image/sampler words are the measurement)' % n for n, m, a in J],
        'capsvtex solver single-var texture jobs (gencapsvtex.py)',
    )
    open(os.path.join(out, 'README.txt'), 'w').write(
        'capsvtex (gencapsvtex.py). 10 captri19 va jobs from $PVRSP/solver/jobs.txt (addru, addrv, aniso, maxlod, lodbias).\n'
        'Check: python3 pvr/sh/runcap.py $PVRSP/capsvtex --list\n'
    )
    print('%d runs, %d failures, pred sha256 %s' % (len(J), bad, h))
    return 1 if bad else 0

if __name__ == '__main__':
    sys.exit(main())
