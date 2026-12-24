#!/usr/bin/env python3
"""Capture package capui7: points, line strips, and lines whose program has a varying (UICAP-NOTES, "Lines").
usage: gencapui7.py OUTDIR     as gencapui2.py, whose program, shaders and package it shares
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencapui2 as g

# As iOS's points: a colour goes through, and the program writes the size, 1 as a constant ("point"); "sized": the size is a constant of the draw (p.z).
P = 'layout(push_constant) uniform P { vec4 c; uint tex, smp, levels; float z; } p;'
for name, size in (('point', '1.0'), ('sized', 'p.z')):
    g.FS[name] = g.FS['vary']
    g.VS[name] = '#version 460\nlayout(location = 0) in vec4 v;\n' + P + '\nlayout(location = 0) out vec4 c;\nvoid main() { c = p.c; gl_PointSize = %s; gl_Position = v; }\n' % size


def jobs():
    ios = 'vpush=1 w=780 h=1740 att=rgba16f,r32f load=1 scene='
    # iOS's own: 136 to 676 points of size 1, lists of 76 to 364 corners, without indices, and triangles with the same program.
    for n in (136, 155, 245, 676): g.job('o_%d' % n, ios + 'points seg=%d' % n, 'point')
    for n in (126, 238, 364): g.job('q_%d' % n, ios + 'lines seg=%d' % (n // 2), 'point')
    for n in (100, 300): g.job('r_%d' % n, ios + 'tris tris=%d' % n, 'point')
    # The size: where is it, if it is in the state at all? And points whose middle is outside.
    for s in (1, 2, 3.5, 8, 64, 511): g.job('o_size%s' % str(s).replace('.', '_'), ios + 'points seg=40 psize=%g' % s, 'sized')
    for s in (1, 8, 64): g.job('o_out%d' % s, ios + 'points seg=40 out=1 psize=%d' % s, 'sized')
    # Strips: iOS's recording has none. Without indices, with indices, with restart on and nothing to restart at, and with it in use.
    for n in (39, 76, 155): g.job('k_%d' % n, ios + 'lstrip seg=%d' % n, 'vary')
    for n in (39, 76, 155):
        g.job('k_i%d' % n, ios + 'ilstrip seg=%d' % n, 'vary'); g.job('k_r%d' % n, ios + 'ilstrip restart=1 seg=%d' % n, 'vary'); g.job('k_c%d' % n, ios + 'ilstrip restart=1 cut=8 seg=%d' % n, 'vary')


README = '''%(name)s (prepared 2026-12-24 by pvr/sh/gencapui7.py, NOT run). %(n)d vendor Vulkan captures: points, line strips, lines with a varying.
o_N: N points of size 1, the program's constant; o_sizeS: 40 points of size S, a constant of the draw; o_outS: the same, every third one's middle outside the target.
q_N: line lists of N corners with the points' program; r_N: N triangles with it.
k_N, k_iN, k_rN, k_cN: a line strip of N corners: without indices; with 16-bit indices; restart on, no such index; restart in use, every 8th index.
iOS's recording: 235 draws of points and 249 of line lists, all without indices; no strip and no line or point draw with indices, so no 32-bit ones here.
push/captri = pvr/capcover.c (capui2's program with these scenes), sha256 %(sha)s; .so files as in %(so)s.
Every job checks its own picture. No submit of ours. Log mode: about 3 s a job over the cable.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
Read the result:  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s -v
'''
PRED = '''Every job: RESULT PASS (near counts too: the colour goes through a varying). SKIP for a size the driver does not have.
"X of M": the item's bits under the mask M are X. A key with ? is a guess: the object type of a point (4) and the words of point and strip draws are read off
the lines' and triangles' (primitive in bits 19 to 21: list of lines 1, of triangles 4), and may be wrong. q_N and r_N are no guess: a varying changes nothing in those bits.
Open, nothing is claimed: whether triangles keep the program's point size (item 17, bit 18, in r_N), the size of a point in the state, item 21 of points, what restart changes for lines, whether a point whose middle is outside is drawn.
'''

if __name__ == '__main__':
    sys.exit(g.main(jobs, README, PRED))
