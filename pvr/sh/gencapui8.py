#!/usr/bin/env python3
"""Capture package capui8: triangles, lines and points in one pass (UICAP-NOTES section 16): what the pass's own words are, 3D +0x44 and +0x48 above all.
usage: gencapui8.py OUTDIR     as gencapui2.py, whose program, shaders and package it shares
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencapui2 as g
import gencapui7   # its shaders: "point", the program of all of them


def jobs():
    def mix(name, draws, base='w=780 h=1740 att=rgba16f,r32f load=1'): g.job('j_' + name, 'vpush=1 %s scene=mix mix=%s' % (base, draws), 'point')
    # Four of iOS's own passes (run1 has 249 line draws, all in passes like these): kinds, numbers, sizes and formats as recorded.
    mix('ios1', 'T8,T8,T8,T6,S2,L63,P244,' + ','.join(['T8'] * 18) + ',T4,T2'); mix('ios2', 'T40,T40,L157,P676,T2,T2,T2,T2', 'w=190 h=298 att=rgba16f')
    mix('ios3', 'S2,L39,P150,L39,P148,T2', 'w=72 h=44 att=rgba16f'); mix('ios4', 'T12,T14,T12,L114')
    # The orders, two kinds at a time; T alone and L alone are known, and here for this program with several draws.
    for n, m in (('t', 'T2,T2'), ('l', 'L10,L20,L30'), ('tl', 'T2,L63'), ('lt', 'L63,T2'), ('tlt', 'T2,L63,T2'), ('sl', 'S2,L63'), ('tp', 'T2,P136'), ('pt', 'P136,T2'), ('lp', 'L63,P136'), ('pl', 'P136,L63')): mix(n, m)
    # Is it a matter of how many?
    mix('t300l1', 'T300,L1'); mix('t2l1000', 'T2,L1000')
    # With a depth buffer, which iOS's have not: tested by none, and tested and written by all.
    d = 'w=780 h=1740 att=rg32f,bgra8 load=1 ds=d32s8 dval=1'
    mix('dl', 'L63', d); mix('dtl', 'T2,L63', d); mix('dtlw', 'T2,L63', d + ' mdc=3 mdw=1')


README = '''%(name)s (prepared 2026-12-24 by pvr/sh/gencapui8.py, NOT run). %(n)d vendor Vulkan captures: triangles (T), a triangle strip (S), lines (L) and points (P) in one pass.
The vendor's 3D command has 00784000 at +0x44 and +0x48 for lines alone (20 captures) and 00787000 for all that has no line. What has a pass with both?
j_ios1 to j_ios4: iOS's own passes with lines, as recorded; the others: two kinds in each order; how many of each; with a depth buffer (j_d*).
One program for all, one pipeline for each kind of primitive, as metal2vulkan makes them; every draw in rows of its own.
push/captri = pvr/capcover.c (capui7's program with the scene "mix"), sha256 %(sha)s; .so files as in %(so)s.
Every job checks its own picture. No submit of ours. Log mode.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
Read the result:  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s -v
'''
PRED = '''Every job: RESULT PASS (near counts too).
Each draw has the words and states of its kind as capui7 has them, whatever stands before it: no guess.
Open, nothing is claimed: 3D +0x44 and +0x48 of a pass with lines and others; but j_t has 00787000 and j_l 00784000. And which state items come again when the kind changes.
'''

if __name__ == '__main__':
    sys.exit(g.main(jobs, README, PRED))
