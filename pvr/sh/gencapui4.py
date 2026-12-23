#!/usr/bin/env python3
"""Capture package capui4: what the vendor does when a pass like iOS's has more corners than ours survives (about 1,165; UI-PASSES-PLAN, "Dropped passes").
Every vendor capture with more than 900 corners had a vertex program that passes on the position alone and loads nothing; there TA +0x5c is 0, in ours 0x10000.
usage: gencapui4.py OUTDIR     as gencapui2.py, whose program, shaders and package it shares
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencapui2 as g


def jobs():
    base = 'vpush=1 w=780 h=1740 att=rgba16f,r32f load=1 scene=tris tris=%d'
    # Full grids: 338, 450, 1058, 4050 triangles, so 1014, 1350, 3174 and 12150 corners.
    for n in (300, 400, 1000, 4000): g.job('v_%d' % n, base % n, 'vary')
    for n in (400, 1000): g.job('v_%d_split' % n, (base + ' split=130') % n, 'vary')
    for n in (300, 400, 1000, 4000): g.job('v_%d_trans' % n, (base + ' trans=1') % n, 'vary')


README = '''%(name)s (prepared 2026-12-23 by pvr/sh/gencapui4.py, NOT run). %(n)d vendor Vulkan captures: passes of 1,014 to 12,150 corners whose vertex program is like iOS's.
A pass of ours is dropped by the GPU from about 1,165 corners on. The vendor's own pass of the same shape: does it do anything else from there on?
v_N: about N triangles in one draw; _split: in 130 draws; _trans: the colours behind colour 0 are transient, as in the capture our own kick is made from.
push/captri = pvr/capcover.c (capui2's program with three more options), sha256 %(sha)s; .so files as in %(so)s.
Every job checks its own picture. No submit of ours. Log mode, 780x1740: about 3 s a job over the cable.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
Read the result:  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s -v; every changed word: --diff v_300 v_4000
'''
PRED = '''Every job: RESULT PASS (near counts too: the colour goes through a varying). The words: pvr/tools/uicover_read.py --predict.
From v_300 to v_4000 the TA and 3D commands change in moved addresses only, as in capui2. With transient colours the kick gets no spill buffer (56 older captures).
'''

if __name__ == '__main__':
    sys.exit(g.main(jobs, README, PRED))
