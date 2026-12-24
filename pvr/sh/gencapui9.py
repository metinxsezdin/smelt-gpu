#!/usr/bin/env python3
"""Capture package capui9: passes that clear into what iOS's 542, 554 and 550 are drawn as (UICAP-NOTES section 13: of these clears capui2 has one, one and one).
usage: gencapui9.py OUTDIR     as gencapui2.py, whose program, shaders and package it shares
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencapui2 as g


def jobs():
    # 542: RGBA16F, RG32F and BGRA8 behind it, depth and stencil; 111 of iOS's 167 clear, at these two sizes. Colours a half holds exactly.
    f = 'c0=rgba16f att=rg32f,bgra8 ds=d32s8 scene=ios w=%d h=%d load=0 clr=%s'
    for n, w, h, c in (('zero', 352, 352, '0,0,0,0'), ('ones', 704, 352, '1,1,1,1'), ('mixed', 704, 352, '0.25,-1,2,0.5'), ('small', 64, 64, '0.5,0.25,0.125,1'), ('zero2', 704, 352, '0,0,0,0')): g.job('f_' + n, f % (w, h, c), 'flat')
    # 554: A2R10G10B10 with RGBA16F and R32F; 550: with RGBA16F alone. iOS's sizes.
    b = 'c0=a2r10 att=%s w=%d h=%d load=0 clr=%s'
    for n, w, h, c in (('zero', 780, 1740, '0,0,0,0'), ('ones', 195, 435, '1,1,1,1'), ('mixed', 195, 435, '0.75,0,0.25,1')): g.job('b_' + n, b % ('rgba16f,r32f', w, h, c), 'flat')
    for n, w, h, c in (('two_zero', 294, 294, '0,0,0,0'), ('two_ones', 164, 164, '1,1,1,1'), ('two_large', 782, 1742, '0,0,0,1')): g.job('b_' + n, b % ('rgba16f', w, h, c), 'flat')


README = '''%(name)s (prepared 2026-12-24 by pvr/sh/gencapui9.py, NOT run). %(n)d vendor Vulkan captures: passes that clear into RGBA16F + RG32F + BGRA8 (f_*, iOS's 542) and into A2R10G10B10 (b_*,
iOS's 554 with two attachments behind it, 550 with one: b_two_*).
capui2 has one clear of each kind and the loads. What is wanted: which words of the background hold the clear colour, and how a ten-bit colour is given.
push/captri = pvr/capcover.c (capui8's program, unchanged), sha256 %(sha)s; .so files as in %(so)s.
Every job checks its own picture. No submit of ours. Log mode.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
Read the result:  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s -v
'''
PRED = '''Every job: RESULT PASS (near counts too).
f_*: background start word 001f0006, five values of which the first two are the clear colour as halves (red and green, blue and alpha) and the others 0; 3D +0x4c 00037540;
the same background program in all five. From one capture (capui2 f_352x352_clr), so a guess.
b_*: capui2's two say that the colour is given as two halves a word; which word holds what is a question for a colour with four unlike channels (b_mixed).
'''

if __name__ == '__main__':
    sys.exit(g.main(jobs, README, PRED))
