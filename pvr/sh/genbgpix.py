#!/usr/bin/env python3
"""Capture batch bgpix (16 runs, OWNBYTES-NOTES 7): the background and per-pixel USC programs (0xe000249280 and
0xe000249600, both `0b8e8204 00084080, dc010180, aa760080, 1c030080` in every capture so far) against the clear
colour and the target format. Fit: 10 runs in OUTDIR/fit. Blind: 6 runs in OUTDIR/blind, a separate CAPDIR, so no
glob over the fit outputs reads a blind dump; score blind runs once, with the predictions frozen in
OWNBYTES-NOTES 7.3 before they are opened.

usage: genbgpix.py OUTDIR SPVDIR       write the two CAPDIRs
       genbgpix.py --score CAPDIR       per run: bg / per-pixel USC words, constants +0x1c0 (clear word), 3D-side
                                        words are left to smelt's comparisons
  SPVDIR  holds tri.vert.spv and tri.frag.spv of the default triangle (e.g. SP/cap21/push/tex/single_lin_32).
captri: pvr/captri13.c (captri12 + clearcol=), built with the NDK as in GFX-NOTES ("Build"), into OUTDIR/*/push/captri
with vadump_gfx.so and fulllog_gfx.so. Mode va: the USC buffer 0xe000246000 and the constants are dumped.
Run with sh/runcap.py OUTDIR/fit, then OUTDIR/blind, under the standing rules (iOS off, stop on a fence > 5 ms).
"""
import os, shutil, sys

C = 'colour=0xc3965a21'
FIT = [
    ('f01_ctl', 'size=32'),                                     # control: clear 0xff400000, RGBA8 optimal
    ('f02_black', 'size=32 clearcol=0xff000000'),
    ('f03_zero', 'size=32 clearcol=0x00000000'),               # alpha 0
    ('f04_white', 'size=32 clearcol=0xffffffff'),
    ('f05_ramp', 'size=32 clearcol=0x80402010'),
    ('f06_bgra', 'size=32 format=bgra8'),
    ('f07_bgra_ramp', 'size=32 format=bgra8 clearcol=0x80402010'),
    ('f08_lin', 'size=32 tiling=linear'),
    ('f09_lin_bgra_ramp', 'size=32 tiling=linear format=bgra8 clearcol=0x80402010'),
    ('f10_s64', 'size=64'),
]
BLIND = [
    ('b01_rgba', 'size=32 clearcol=0x11223344'),
    ('b02_bgra', 'size=32 format=bgra8 clearcol=0xff00ff00'),
    ('b03_lin', 'size=32 tiling=linear clearcol=0x7f7f7f7f'),
    ('b04_lin_bgra', 'size=32 tiling=linear format=bgra8 clearcol=0x00ff0000'),
    ('b05_s64', 'size=64 clearcol=0x01020304'),
    ('b06_bgra2', 'size=32 format=bgra8 clearcol=0xfedcba98'),
]


def write(cap, jobs, spv):
    for n, _ in jobs:
        d = os.path.join(cap, 'push', 'tex', n); os.makedirs(d)
        for f in ('tri.vert.spv', 'tri.frag.spv'):
            shutil.copy(os.path.join(spv, f), d)
    with open(os.path.join(cap, 'jobs.txt'), 'w') as j:
        for n, args in jobs: j.write('%s va %s %s dir=tex/%s\n' % (n, args, C, n))


def score(cap):
    import glob, struct
    for p in sorted(glob.glob(os.path.join(cap, 'out', '*.va.ta3d'))):
        d = open(p, 'rb').read(); o = 0; B = {}
        while o < len(d):
            va, ln, fl = struct.unpack_from('<QQQ', d, o); o += 24; B[va] = d[o:o + ln]; o += ln
        def rd(a, n):
            for va, x in B.items():
                if va <= a and a + 4 * n <= va + len(x): return list(struct.unpack_from('<%dI' % n, x, a - va))
            return None
        k = [va for va in B if 0x8000370000 <= va < 0x8000400000 and rd(va + 0x1d0, 1) == [0x04001100]]
        hx = lambda w: ' '.join('%08x' % x for x in w) if w else 'absent'
        # Programs found through their USC-start descriptors (bg: PDS 0x1d680, per-pixel: 0x1db80), not by address:
        # other captures place them elsewhere.
        def prog(desc):
            e = rd(0xda00000000 + desc, 1)
            return rd(0xe000000000 + (e[0] << 2), 5) if e and e[0] else None
        print('%-20s bg %s | pix %s | clear %s' % (os.path.basename(p)[:-8], hx(prog(0x1d680)), hx(prog(0x1db80)),
              hx(rd(k[0] + 0x1c0, 1)) if k else 'consts?'))
    return 0


def main():
    a = sys.argv[1:]
    if len(a) == 2 and a[0] == '--score': return score(a[1])
    if len(a) != 2: print(__doc__); return 1
    out, spv = os.path.abspath(a[0]), a[1]
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    for f in ('tri.vert.spv', 'tri.frag.spv'):
        if not os.path.exists(os.path.join(spv, f)): print('missing %s in %s' % (f, spv)); return 1
    write(os.path.join(out, 'fit'), FIT, spv)
    write(os.path.join(out, 'blind'), BLIND, spv)
    print('%d fit + %d blind runs; build captri13 into %s/{fit,blind}/push/captri' % (len(FIT), len(BLIND), out))
    return 0


if __name__ == '__main__':
    sys.exit(main())
