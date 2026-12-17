#!/usr/bin/env python3
"""Vertex output groups (one-word USC groups, low 7 bits 0x3a, bit 31 set): source-field rule, fitted on one set of
captures and tested on the others. See pvr/VERTEX-NOTES.md section 7.

  vtxout.py DIR      DIR = folder with the genvert vadumps vNN_*.va.ta3d (vendor data, never in the repository)

What the tool does, per capture:
  1. reads the vertex PDS data (stream word 24), the shared DMA (stream words 2-4: ao, word count) and the DMA'd words;
  2. turns every gl_Position / varying component of the GLSL source (table SRC below, copied from sh/genvert.py) into an
     expected source: A0/A1 (attribute word 0/1) or Sn (shared register n = ao + index of the value in the DMA'd block);
  3. predicts the multiset of source codes of the output groups with the frozen rule RULE and compares it with the
     multiset read from the groups. The output slot is NOT decoded, so the test is on the multiset only.
Labels: FIT = captures the rule was read from; everything else is held out.
"""
import os, struct, sys
from collections import Counter
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from vtx import load_va, rd, usc_groups, PDS, USC, STREAM  # noqa: E402

FIT = ['v00_vb', 'v01_yx', 'v03_w1z', 'v06_ord', 'v18_const']

# Frozen rule (read from FIT only, 2026-12-17). Source code = (bank, nibble): bank = bit 18 (1 attribute, 0 shared),
# nibble = bits 12-15. Attribute: A0 (first fetched word) -> 5, A1 -> 4. Shared: S2 -> 2, S3 -> 3, S4 -> 8.
RULE = {'A0': (1, 5), 'A1': (1, 4), 'S2': (0, 2), 'S3': (0, 3), 'S4': (0, 8)}   # S4 from v18 alone: [guess]

F = lambda x: struct.unpack('<I', struct.pack('<f', x))[0]
C = [33 / 255, 90 / 255, 150 / 255, 195 / 255]
# per variant: the output components that come straight from an attribute word or a constant (None = computed by ALU
# groups first: not a direct source, left out)
SRC = {
    'v00_vb': ['A0', 'A1', .5, 1.], 'v01_yx': ['A1', 'A0', .5, 1.], 'v02_zw': ['A0', 'A1', .25, 1.],
    'v03_w1z': ['A0', 'A1', 1., 1.], 'v04_z0': ['A0', 'A1', 0., 1.], 'v06_ord': [1., .5, 'A1', 'A0'],
    'v18_const': [0., 0., .5, 1.], 'v14_vid': [None, 0., .5, 1.], 'v05_xx': ['A0', None, .5, 1.],
    'v20_tmp': [None, None, .5, 1.], 'v21_tmp8': ['A0', 'A1', .5, 1.], 'v29_w2': [None, None, 1., 2.],
    'v30_neg': [None, None, .5, 1.], 'v27_psize': ['A0', 'A1', .5, 1., 1.], 'v28_clip': ['A0', 'A1', .5, 1., 1.],
    'v22_vary': ['A0', 'A1', .5, 1.] + C, 'v23_flat': ['A0', 'A1', .5, 1.] + C,
    'v24_v2': ['A0', 'A1', .5, 1.] + C[:2], 'v25_two': ['A0', 'A1', .5, 1.] + C + [0., 0., 0., 0.],
    'v26_attr': ['A0', 'A1', .5, 1., None, None, .25, 1.],
}


def capture(p):
    B = load_va(p); s = rd(B, STREAM, 32)
    vcode = (s[22] & 0xfffffff) << 4; voff = s[24]
    code = rd(B, PDS + vcode, 4); d = rd(B, PDS + voff, 16)
    usc = None
    for w in code:                      # dout.U: src0 = 64-bit reg q, vertex data offset by the 4 preloaded words
        if w >> 28 == 0xf and w & 7 == 2:
            q = (w >> 3) & 0x7f; usc = USC + (d[2 * q - 4] << 2)
        if w >> 28 == 0xf and (w >> 26) & 1: break
    sd = rd(B, PDS + s[4], 3)           # shared program: one DOUTD {addr, ctrl} at words 0-2 in every vb capture
    ao, n = (sd[2] >> 13) & 0x1fff, sd[2] & 0xfff
    lit = rd(B, sd[0] | sd[1] << 32, n)
    groups = [g[0] for g in usc_groups(B, usc) if len(g) == 1 and g[0] & 0x7f == 0x3a]
    return dict(ao=ao, lit=lit, groups=groups)


def expected(name, c):
    out = []
    for v in SRC[name]:
        if v is None: continue
        if isinstance(v, str): out.append(v); continue
        if F(v) not in c['lit']: out.append('S?'); continue
        out.append('S%d' % (c['ao'] + c['lit'].index(F(v))))
    return out


def code(w): return ((w >> 18) & 1, (w >> 12) & 0xf)


def main(a):
    if not a: print(__doc__); return 1
    tot = {'fit': [0, 0], 'held-out': [0, 0]}; fitw = set(); rep = 0
    for name in FIT:
        p = os.path.join(a[0], name + '.va.ta3d')
        if os.path.exists(p): fitw |= set(capture(p)['groups'])
    for name in SRC:
        p = os.path.join(a[0], name + '.va.ta3d')
        if not os.path.exists(p): continue
        c = capture(p); part = 'fit' if name in FIT else 'held-out'
        exp = expected(name, c)
        got = Counter(code(w) for w in c['groups'])
        # a source outside the table counts as a miss: the table claims absolute indices, and v22/v24 contradict it
        # (word 81402e3a reads 0.5 from S6 in v22 and from S4 in v24)
        want = Counter(RULE.get(e, ('?', e)) for e in exp)
        ok = all(got[k] >= v for k, v in want.items())   # every direct source present (ALU-fed groups are extra)
        same = part == 'held-out' and all(w in fitw for w in c['groups'])
        rep += ok and same
        tot[part][0] += ok; tot[part][1] += 1
        print('%-10s %-8s %s%s  expected %s  groups %s' % (name, part, 'OK  ' if ok else 'MISS',
              ' (every group word already in the fit set)' if same else '', exp, ' '.join('%08x' % w for w in c['groups'])))
    for k, (r, n) in tot.items(): print('%s: %d/%d' % (k, r, n))
    print('held-out OK whose group words all occur in the fit set (not independent): %d' % rep)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
