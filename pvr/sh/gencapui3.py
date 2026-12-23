#!/usr/bin/env python3
"""Capture package capui3: the order of a level smaller than half its block, which capui2's 20x40 showed once (pvr/UICAP-NOTES.md section 13).
usage: gencapui3.py OUTDIR     as gencapui2.py, whose program, shaders and package it shares
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencapui2 as g


def jobs():
    # iOS's three; then the same a level further, on the other side, on both sides; then RGBA16F, whose 104x32 iOS has too.
    for s, n in (((36, 124), 4), ((36, 128), 4), ((68, 128), 4), ((36, 128), 6), ((128, 36), 5), ((36, 36), 5), ((130, 256), 4)): g.job('m_%s_%d' % (g.nm(s), n), 'tex=mips tw=%d th=%d levels=%d' % (*s, n), 'mips', 'va')
    for s, n in (((104, 32), 3), ((36, 128), 4), ((68, 32), 3)): g.job('m_%s_%d_16f' % (g.nm(s), n), 'tex=mips tfmt=rgba16f tw=%d th=%d levels=%d' % (*s, n), 'mips16', 'va')


README = '''%(name)s (prepared 2026-12-23 by pvr/sh/gencapui3.py, NOT run). %(n)d vendor Vulkan captures: where the texels of a level lie that is no more than half its block on a side.
iOS samples such images (36x124, 36x128, 68x128 with 4 levels). capui2 has one, 20x40, and there the frozen rule was wrong.
push/captri = pvr/capcover.c, as in capui2 (ran there 62 times without a stop), sha256 %(sha)s; .so files as in %(so)s.
Every job checks its own picture. No submit of ours. "va" mode only, small images: under a minute over the cable.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
Read the result:  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s -v
'''
PRED = '''Every job: RESULT PASS. The words: pvr/tools/uicover_read.py --predict.
A level starts where the halved blocks put it, as before. New: inside, its texels are in the order of its OWN size rounded up to powers of two (2x5 as 2x8), not of the halved block.
The reader scores the places by this rule; it is the same as the old one wherever no level is that small.
'''

if __name__ == '__main__':
    sys.exit(g.main(jobs, README, PRED))
