#!/usr/bin/env python3
"""Capture package capempty: passes that draw nothing (UICAP-NOTES section 21). Smelt's job for one (`SMELT_UI_EMPTY`) has its commands from a single capture (tri r05_clear, 32x32).
usage: gencapempty.py OUTDIR     as gencapui2.py, whose program, shaders and package it shares
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencapui2 as g


def jobs():
    three, two = 'att=rgba16f,r32f', 'att=rgba16f'
    def both(name, args):   # beside each the same pass with one draw, for the comparison word by word
        g.job('e_' + name, args + ' scene=none', 'flat'); g.job('g_' + name, args + ' scene=one', 'flat')
    # iOS's own: 780x1740 with three colours, 812x164 and 758x110 with two, all cleared to 0.
    both('780x1740', three + ' w=780 h=1740 clr=0,0,0,0')
    g.job('e_812x164', two + ' w=812 h=164 clr=0,0,0,0 scene=none', 'flat')
    both('colour', three + ' w=780 h=1740 clr=0.2,0.4,0.6,1')
    g.job('e_64x64', 'w=64 h=64 clr=1,0,0,1 scene=none', 'flat')
    both('half', 'c0=rgba16f w=832 h=1792 clr=0.25,-1,2,0.5')
    # The empty pass with 4 samples, resolved, at iOS's size, and with 2.
    both('s4', 'ms=4 rows=0 w=396 h=396 clr=0,0,0,0')
    g.job('e_s2', 'ms=2 rows=0 w=396 h=396 clr=0.2,0.4,0.6,1 scene=none', 'flat')
    # What the vendor does with one that loads and draws nothing: is there a kick at all?
    g.job('e_load', three + ' w=780 h=1740 load=1 scene=none', 'flat')


README = '''%(name)s (prepared 2026-12-24 by pvr/sh/gencapempty.py, NOT run). %(n)d vendor Vulkan captures: passes that clear and draw nothing (e_*), four of them beside the same pass with one draw (g_*).
Smelt makes such a job from one capture of 32x32: no table of scissors in the commands, TA +0x5c 0, two bits of 3D +0x44 and +0x48 off. These have to confirm it before SMELT_UI_EMPTY is used on the phone.
push/captri = pvr/capcover.c (capui8's program with the scene "none"), sha256 %(sha)s; .so files as in %(so)s.
Every job checks its own picture. No submit of ours. Log mode.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
Read the result:  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s -v
'''
PRED = '''Every job: RESULT PASS.
e_* that clear with one sample: the stream is the end word alone, and the commands have the words below (from tri r05_clear). g_*: as every pass with one draw.
e_s4, e_s2, e_load: guesses. e_load may have no kick at all, then the reader says that there is no 3D command.
'''

if __name__ == '__main__':
    sys.exit(g.main(jobs, README, PRED))
