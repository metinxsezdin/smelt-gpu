#!/usr/bin/env python3
"""Code patches for the fragment shader of the rawtri render (USC 0xe000249680), for `rawtri --kick ... --patch FILE`.

usage: mkfpatch.py TRI_VA_BIN OUTDIR [FRAGCAP_DIR]
       writes OUTDIR/p0.patch .. p4.patch and prints the predictions; with FRAGCAP_DIR (batch-1 captures, an.txt) also
       q1.patch .. q6.patch (ISA-FRAG-NOTES.md section 7): groups of the vendor variants f09/f10/f11, read from the
       captures at run time, with the source fields set by us. Expected words from frag_fields.unorm8 (the f16 model
       that fits all 180 measured pixel bytes).

The old words are read from tri_va.bin (vendor data), so this file holds only bit positions, no vendor code.
The patch files hold vendor words: keep them out of the repository.
Model (GFX-NOTES.md "Our own fragment code"; INFERRED from 5 groups, not run): the fragment program is groups
G0 (2 words), G1 (3), G2 (2), G3 (3), G4 (4), end (1). Word 0 bits 14, 21, 25 (weights 1, 2, 4) = S, the shared
register read: G0..G3 = 1..4 = R, G, B, A (the PDS DMA puts the 4 colour floats at ao 1..4); the clear program's
matching group has S = 0 (its one word is DMA'd to ao 0).
"""
import struct, sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from frag_fields import load_an, groups as fgroups, setf, unorm8, f32, word, chans, A_FIELD, B_FIELD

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
    if len(sys.argv) > 3: qpatches(w, G, out, load_an(sys.argv[3]))


def qpatches(w, G, out, L):
    """q1-q6: replace base groups by equal-size vendor groups with our source fields. Base: colour at ao 1..4 = sources 1..4."""
    f = {k[:3]: fgroups(L[k]) for k in L if k[:3] in ('f09', 'f10', 'f11')}
    base = [g for _, g in G]; addr = [a for a, _ in G]
    def put(ch, k, g):
        if len(g) != len(base[k]): raise SystemExit('size mismatch G%d: %d vs %d' % (k, len(g), len(base[k])))
        ch[k] = g
    def exp(col, fn):   # fn(c) -> {byte: float result}; other bytes are moves (exact)
        c = chans(col); b = [(col >> 8 * i) & 255 for i in range(4)]
        for i, x in fn(c).items(): b[i] = unorm8(x)
        return word(b)
    K = COLOUR; M = 0x0d0bff07
    Q = {}
    ch = {}; put(ch, 0, setf(f['f09'][0], A_FIELD, 4))
    Q['q1'] = ('G0 <- f09 G0 (fmul A*0.5) with A=4: R byte = A*0.5', ch, K, exp(K, lambda c: {0: f32(c[3] * .5)}))
    ch = {}; put(ch, 2, setf(f['f09'][2], A_FIELD, 1))
    Q['q2'] = ('G2 <- f09 G2 with A=1: B byte = R*0.5', ch, K, exp(K, lambda c: {2: f32(c[0] * .5)}))
    ch = {}; put(ch, 1, setf(f['f11'][1], A_FIELD, 4))
    Q['q3'] = ('G1 <- f11 G1 (fadd A+0.125, 3 words) with A=4: G byte = A+0.125', ch, K, exp(K, lambda c: {1: f32(c[3] + .125)}))
    ch = {}; put(ch, 3, setf(f['f11'][3], A_FIELD, 1))
    Q['q4'] = ('G3 <- f11 G3 with A=1: A byte = R+0.125', ch, K, exp(K, lambda c: {3: f32(c[0] + .125)}))
    ch = {}
    for k in range(4): put(ch, k, f['f09'][k])
    Q['q5'] = ('G0-G3 <- f09 groups (c*0.5), colour 0d0bff07: rounding on the GPU with our program (vendor b23 gave 07068003)',
               ch, M, exp(M, lambda c: {i: f32(c[i] * .5) for i in range(4)}))
    ch = {}; put(ch, 0, setf(setf(f['f10'][0], A_FIELD, 1), B_FIELD, 2))
    Q['q6'] = ('G0 <- f10 G0 (fmul A*B) with A=1, B=2: R byte = R*G', ch, K, exp(K, lambda c: {0: f32(c[0] * c[1])}))
    for name, (what, ch, col, pred) in Q.items():
        lines = ['# %s: %s' % (name, what), '# rawtri --kick %08x 0 --patch %s.patch --expect %08x' % (col, name, pred),
                 '# fields used: A=(6,12,20), B=(22,32,38) [meas, held-out in batch 2]; value model f16 [fit 180/180]']
        for k in sorted(ch):
            for i, (o, n) in enumerate(zip(base[k], ch[k])):
                if o != n: lines.append('%x 1 %08x %08x' % (addr[k] + 4 * i, o, n))
        open(os.path.join(out, name + '.patch'), 'w').write('\n'.join(lines) + '\n')
        print('%s  --kick %08x  expect %08x  %s' % (name, col, pred, what))


if __name__ == '__main__':
    main()
