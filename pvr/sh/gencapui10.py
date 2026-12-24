#!/usr/bin/env python3
"""Capture package capui10: RGBA16F with RG32F and RGBA16F behind it (run kinds1: 20 passes of 194x194 that load, all refused as `ui-target-format:115`). No capture has this set.
usage: gencapui10.py OUTDIR     as gencapui2.py, whose program, shaders and package it shares
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencapui2 as g


def jobs():
    # 24 bytes a pixel, where 542's set has 20. With and without depth: the refusal does not say which iOS's has.
    f = 'c0=rgba16f att=rg32f,rgba16f %sscene=ios w=%d h=%d load=%d%s'
    d = 'ds=d32s8 '
    for w, h in ((194, 194), (352, 352), (64, 48)):
        g.job('h_%dx%d_load' % (w, h), f % (d, w, h, 1, ''), 'flat')
        g.job('h_%dx%d_plain' % (w, h), f % ('', w, h, 1, ''), 'flat')
    for n, w, h, c in (('zero', 194, 194, '0,0,0,0'), ('mixed', 194, 194, '0.25,-1,2,0.5'), ('small', 64, 48, '0.5,0.25,0.125,1')): g.job('h_clr_' + n, f % (d, w, h, 0, ' clr=' + c), 'flat')


README = '''%(name)s (prepared 2026-12-24 by pvr/sh/gencapui10.py, NOT run). %(n)d vendor Vulkan captures: passes into RGBA16F with RG32F and RGBA16F behind it, 24 bytes a pixel in the tile.
iOS has them (kinds1: 20 passes, 194x194, all loading); we refuse them by name. What is wanted: the tile words of each attachment, the end-of-tile and background programs, and 3D +0x4c and +0x50.
push/captri = pvr/capcover.c (capempty's program, unchanged), sha256 %(sha)s; .so files as in %(so)s.
Every job checks its own picture. No submit of ours. Log mode.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
Read the result:  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s -v
'''
PRED = '''Every job: RESULT PASS (near counts too).
Colour 0 in the tile words 0 and 1, as in 542's set and with RGBA16F alone behind it. Guess: RG32F in 2 and 3, the other RGBA16F in 4 and 5.
Clears: the first two values of the background are the clear colour as halves (as capui9's 14). Guess: six values in all.
With depth and without: the same end-of-tile program (capui1's z_* say so for BGRA8).
Not predicted: whether six words a pixel still leave the tile at its size.
'''

if __name__ == '__main__':
    sys.exit(g.main(jobs, README, PRED))
