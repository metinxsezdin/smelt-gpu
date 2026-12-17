#!/usr/bin/env python3
"""Code patches for the fragment shader of the rawtri render (USC 0xe000249680), for `rawtri --kick ... --patch FILE`.

usage: mkfpatch.py TRI_VA_BIN OUTDIR      writes OUTDIR/p0.patch .. p4.patch and prints the predictions

The old words are read from tri_va.bin (vendor data), so this file holds only bit positions, no vendor code.
The patch files hold vendor words: keep them out of the repository.
Model (GFX-NOTES.md "Our own fragment code"; INFERRED from 5 groups, not run): the fragment program is groups
G0 (2 words), G1 (3), G2 (2), G3 (3), G4 (4), end (1). Word 0 bits 14, 21, 25 (weights 1, 2, 4) = S, the shared
register read: G0..G3 = 1..4 = R, G, B, A (the PDS DMA puts the 4 colour floats at ao 1..4); the clear program's
matching group has S = 0 (its one word is DMA'd to ao 0).
"""
import struct, sys, os

FRAG = 0xe000249680
S_BITS = (14, 21, 25)
LANE_BITS = (5, 8, 18)        # set in G0 and G1, clear in G2 and G3; meaning unknown (P4 tests one guess)
COLOUR = 0xc3965a21           # ABGR: R 0x21, G 0x5a, B 0x96, A 0xc3; no byte is 0x00, 0x40 or 0xff


def load(p):
    d = open(p, 'rb').read(); o = 0; B = []
    while o < len(d):
        va, ln, fl = struct.unpack('<QQQ', d[o:o + 24]); o += 24; B.append((va, d[o:o + ln])); o += ln
    return B


def words(B, a, n):
    for va, x in B:
        if va <= a and a + 4 * n <= va + len(x): return list(struct.unpack('<%dI' % n, x[a - va:a - va + 4 * n]))
    raise SystemExit('address %#x not in the dump' % a)


def get_s(w): return sum((w >> b & 1) << i for i, b in enumerate(S_BITS))
def set_s(w, s):
    for i, b in enumerate(S_BITS): w = (w & ~(1 << b)) | ((s >> i & 1) << b)
    return w


def chan(c, k): return c >> (8 * k) & 0xff
def abgr(r, g, b, a): return r | g << 8 | b << 16 | a << 24


def main():
    B = load(sys.argv[1]); out = sys.argv[2]
    w = words(B, FRAG, 15)
    # split into groups (bit 31 ends a group) and check the shape the model was built on
    G, cur = [], []
    for i, x in enumerate(w):
        cur.append(x)
        if x >> 31: G.append((FRAG + 4 * (i + 1 - len(cur)), cur)); cur = []
    if [len(g) for _, g in G] != [2, 3, 2, 3, 4, 1] or [get_s(g[0]) for _, g in G[:4]] != [1, 2, 3, 4]:
        raise SystemExit('fragment program is not the one the model was built on: %s' % [(hex(a), [hex(v) for v in g]) for a, g in G])
    w0 = [g[0] for _, g in G[:4]]; a0 = [a for a, _ in G[:4]]
    R, Gc, Bc, A = (chan(COLOUR, k) for k in range(4))
    P = {
        'p0': ('control: every word rewritten with its own value (tests the patch path)', {},
               COLOUR, 'unchanged %08x' % COLOUR),
        'p1': ('G0 reads S=2 instead of 1 (R lane from the G float)', {0: set_s(w0[0], 2)},
               abgr(Gc, Gc, Bc, A), 'if S is the source but G0 also selects the lane by itself: R byte undefined, G/B/A right'),
        'p2': ('swap S of G0 and G1 (R<->G)', {0: set_s(w0[0], 2), 1: set_s(w0[1], 1)},
               abgr(Gc, R, Bc, A), 'unchanged if bits 14/21 select both source and lane (or the old code still runs)'),
        'p3': ('all four groups read S=3 (B in every channel)', {k: set_s(w0[k], 3) for k in range(4)},
               abgr(Bc, Bc, Bc, Bc), 'A from B as well; alpha has no effect on the picture (blend off, mask 0xf)'),
        'p4': ('exchange bits 5, 8, 18 between G0 and G2, S kept', {
                   0: sum(((w0[2] if b in LANE_BITS else w0[0]) >> b & 1) << b for b in range(32)),
                   2: sum(((w0[0] if b in LANE_BITS else w0[2]) >> b & 1) << b for b in range(32))},
               COLOUR, 'if bits 5/8/18 choose the output byte pair: R<->B, %08x' % abgr(Bc, Gc, R, A)),
    }
    os.makedirs(out, exist_ok=True)
    for name, (what, ch, pred, alt) in P.items():
        lines = ['# %s: %s' % (name, what), '# rawtri --kick %08x 0 --patch %s.patch --expect %08x' % (COLOUR, name, pred),
                 '# alternative outcome: %s' % alt]
        if not ch: ch = {0: w0[0]}
        for k in sorted(ch): lines.append('%x 1 %08x %08x' % (a0[k], w0[k], ch[k]))
        open(os.path.join(out, name + '.patch'), 'w').write('\n'.join(lines) + '\n')
        print('%s  expect %08x  %s' % (name, pred, what)); print('      alt: %s' % alt)


if __name__ == '__main__':
    main()
