#!/usr/bin/env python3
"""Capture package capui6: the table of a pass's scissors (UICAP-NOTES section 15) at iOS's other target sizes, and whether a viewport takes room in it.
usage: gencapui6.py OUTDIR     as gencapui2.py, whose program, shaders and package it shares
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencapui2 as g


def jobs():
    base = 'vpush=1 w=%d h=%d att=rgba16f,r32f load=1 scene=tris tris=300 split=%d sciss=%d'
    # The other size our passes are drawn at, and sizes iOS's own have: a compressed colour behind colour 0 rounds them up to 8, or not.
    for w, h in ((832, 1792), (352, 352), (390, 102)):
        for n in (16, 17, 33, 65): g.job('z%dx%d_%d' % (w, h, n), base % (w, h, n, 1), 'vary')
    # Colour 0 alone, half floats: another set of tile words and another background.
    for n in (16, 17, 33, 65): g.job('h_%d' % n, 'vpush=1 w=780 h=1740 c0=rgba16f load=1 scene=tris tris=300 split=%d sciss=1' % n, 'vary')
    for m, k in ((3, 'depth'), (4, 'view'), (5, 'both')):
        for n in (9, 16, 17, 33): g.job('%s_%d' % (k, n), base % (780, 1740, n, m), 'vary')


README = '''%(name)s (prepared 2026-12-23 by pvr/sh/gencapui6.py, NOT run). %(n)d vendor Vulkan captures: one pass with 9 to 65 scissor or viewport changes.
The vendor's table of a pass's scissors grows by 0x80 bytes for every 16 changes at 780x1740 (capui5). Does it at iOS's other sizes, and does a viewport count?
zWxH_N: N draws, a scissor each; h_N: into RGBA16F alone; depth_N: the viewport's range of depth changes N times; view_N: its rectangle; both_N: that and the scissor.
push/captri = pvr/capcover.c (capui2's program with one more option), sha256 %(sha)s; .so files as in %(so)s.
Every job checks its own picture; no change shows in it. No submit of ours. Log mode: about 3 s a job over the cable.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
Read the result:  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s -v
'''
PRED = '''Every job: RESULT PASS (near counts too: the colour goes through a varying).
zWxH_N and h_N: TA +0x50 = 3D +0xa0 = 3D +0xa8 = 0x11f080 + 0x80 * (N / 16, rounded up): 16 -> 11f100, 17 -> 11f180, 33 -> 11f200, 65 -> 11f300. TA +0x48 = 3D +0x98 = 0x11f080.
Open, nothing is claimed: depth_N, view_N, both_N. If a viewport takes an entry of its own, both_9 has 11f180 and both_17 11f200; if not, 11f100 and 11f180.
'''

if __name__ == '__main__':
    sys.exit(g.main(jobs, README, PRED))
