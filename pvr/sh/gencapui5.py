#!/usr/bin/env python3
"""Capture package capui5: how the vendor changes the scissor often in one pass at iOS's size (UI-PASSES-PLAN, "Dropped passes").
Ours is dropped with 18 changes and drawn with 17. The vendor's captures with more (200) are of a 32x32 target.
usage: gencapui5.py OUTDIR     as gencapui2.py, whose program, shaders and package it shares
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencapui2 as g


def jobs():
    base = 'vpush=1 w=780 h=1740 att=rgba16f,r32f load=1 scene=tris tris=300 split=%d'
    g.job('n_40', base % 40, 'vary')
    for n in (2, 16, 17, 18, 19, 40, 130): g.job('s_%d' % n, (base + ' sciss=1') % n, 'vary')
    for n in (17, 18, 40, 130): g.job('w_%d' % n, (base + ' sciss=2') % n, 'vary')


README = '''%(name)s (prepared 2026-12-23 by pvr/sh/gencapui5.py, NOT run). %(n)d vendor Vulkan captures: one pass of 780x1740 with 2 to 130 scissor changes.
A pass of ours is dropped by the GPU with 18 of them and drawn with 17. What does the vendor do from there on?
s_N: 338 triangles in N draws, each with its own scissor (the rows its triangles are in); w_N: every second one the whole target; n_40: 40 draws, no change.
push/captri = pvr/capcover.c (capui2's program with one more option), sha256 %(sha)s; .so files as in %(so)s.
Every job checks its own picture; no scissor cuts anything off. No submit of ours. Log mode, 780x1740: about 3 s a job over the cable.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
Read the result:  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s -v; every changed word: --diff s_17 s_18
'''
PRED = '''Every job: RESULT PASS (near counts too: the colour goes through a varying).
Open, nothing is claimed: whether from s_17 to s_18, or from w_17 to w_18, the TA or 3D command, the state record, the stream or the memory changes in more than one more draw.
'''

if __name__ == '__main__':
    sys.exit(g.main(jobs, README, PRED))
