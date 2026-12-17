#!/usr/bin/env python3
"""Name the words that change between captri captures, in the places where the colour target can be described.

usage: pbe_fields.py LOGDIR BASE RUN... [--all] [--copy]

LOGDIR  folder with fulllog_gfx captures NAME.log, NAME.map.ta3d (dump at the render submit 130.10) and NAME.map
        (dump at the last submit, the 137.4 copy). GPU addresses come from capmap.py (PMR offsets, no guessing).
BASE    name of the reference capture (e.g. r02_base); RUN... the others (e.g. r07_s64).
--copy  use NAME.map (adds the copy's buffers: TDM stream, copy texture state 0xf040031000) instead of NAME.map.ta3d.
--all   every buffer, not only the target-related ones.

Printed per run: the 6.8 image allocations (flags 0x29..), then every changed word of the TA and 3D commands, the
context data (130.13), the TDM command (137.4 +40, 56 bytes) and the buffers, with a name where TARGET-NOTES.md has
one. A buffer that moved (other GPU address in RUN) is paired by allocation order within its heap (moves keep the
order); a pair whose size differs is compared over the shorter length. Buffers with more than 64 changed words
(pixels, rebuilt PDS/stream blocks) are summarised. Vendor bytes are only read; nothing is written.
"""
import os, re, struct, sys

NAMES = {  # (where, byte offset) -> name; where = 'TA', '3D', 'TDM' or a GPU buffer base (base-run address)
    ('TA', 0x84): '(W8-1) | (H8-1)<<16; W8 = W rounded up to 8 (exact for linear)',
    ('TA', 0xa0): 'sync prim FW address (per run)',
    ('3D', 0x68): '(W8-1) | (H8-1)<<16', ('3D', 0x6c): '(W8-1) | (H8-1)<<16',
    ('3D', 0x74): 'float tan15/W8', ('3D', 0x78): 'float tan15/H8', ('3D', 0x7c): 'float sqrt3/W8',
    ('3D', 0x80): 'float sqrt3/H8', ('3D', 0x84): 'float 10.9282*W8', ('3D', 0x88): 'float 10.9282*H8',
    ('3D', 0xf8): 'bits 24-27 clog2 W, 29-32 clog2 H (0 linear), 22 twiddled, 17 rgba8, 11 bgra8, 3 FBC',
    ('3D', 0xfc): 'bit 0 = bit 32 of the +0xf8 field (clog2 H >= 8)',
    ('3D', 0x100): 'H16-1 (H rounded up to 16; exact for linear)', ('3D', 0x104): 'W16-1',
    ('3D', 0x10c): 'pow2(W)-1 (optimal), W-1 = rowPitch/4-1 (linear)',
    ('TDM', 0x18): 'TDM stream address (moves with the allocations)',
    (0xec00000000, 0): 'FBC state table entry 0: (colour VA >> 8) | 1 (| 4 at 256x256)',
    (0xec00000000, 4): 'FBC entry 0: format/layout word, bit 18 = rgba8 (clear bgra8)',
    (0xec00000000, 0x10): 'FBC entry 1: (VA >> 8) | 1', (0xec00000000, 0x14): 'FBC entry 1: format/layout word',
    (0xf040010000, 0x24): 'SPM tex state: (A-1) bits 27-40, (B-1) bits 42-55 of the 64-bit word at +0x20',
    (0xf040010000, 0x28): 'SPM tex state: SPM buffer VA (low 32)',
    (0xf040011000, 0): 'target image state (EOT word 0x04001100): bits 0-2 layout 1 twiddled/4 linear; bit 7 rgba8, 13 bgra8',
    (0xf040011000, 4): 'target image state: (W-1) bits 27-40, (H-1) bits 42-55 of the word at +0',
    (0xf040011000, 8): 'target image state: image VA low 32 (0 with FBC)',
    (0xf040011000, 0xc): 'target image state: 0x40000000 | VA 32-39 | 0x2000 FBC | (pitch/4-1)<<14 linear',
    (0xf040011000, 0x10): 'target image state: 0x100 for bgra8', (0xf040011000, 0x1c): 'target image state: 0x20000 = FBC',
    (0xf040031000, 0): 'copy source state: bits 0-2 layout', (0xf040031000, 8): 'copy source: VA low 32 (0 with FBC)',
    (0xf040031000, 0xc): 'copy source: as target +0xc', (0xf040031000, 0x1c): 'copy source: 0x20000 = FBC',
    (0xe00024a000, 0): 'USC 0xe00024a000: 2520019c without FBC', (0xe00024a000, 4): 'USC 0xe00024a000: 80000478 without FBC',
    (0xe00024a000, 0xc): 'USC 0xe00024a000: 80004480 without FBC',
    (0xf040031000, 4): 'copy source tex state: size fields (word at +0)',
    (0x8000020000, 0xd80): 'state record: constants VA >> 3', (0x8000020000, 0xd88): 'state record: constants VA (low 32)',
    (0x8000375000, 0x128): '0x80000000 | (tx-1), 32x32 tiles', (0x8000375000, 0x12c): 'ty-1',
    (0x8000375000, 0x130): 'float W/2', (0x8000375000, 0x134): 'float W/2',
    (0x8000375000, 0x138): 'float H/2', (0x8000375000, 0x13c): 'float H/2',
    (0x8000375000, 0x194): '(ty-1) | (tx-1)<<18',
    (0x8000375000, 0x1d0): 'end-of-tile word (PDS DMA to the EOT program)',
    (0x8000395000, 0x8c): 'TDM: H-1', (0x8000395000, 0x90): 'TDM: W-1', (0x8000395000, 0x98): 'TDM: W-1',
    (0x8000395000, 0x9c): 'TDM: destination VA (low 32), +0xa0 low byte = bits 32-39',
    (0x8000395000, 0xac): 'TDM: W-1', (0x8000395000, 0xb0): 'TDM: H-1',
    (0xe000246000, 0x3400): 'USC 0xe000249400 +0: changes at 16/64 tiles',
    (0xe000246000, 0x3404): 'USC 0xe000249400 +4: low byte 0x40 >> log2(tiles) up to 8 tiles',
    (0xe000246000, 0x3408): 'USC 0xe000249400 +8: changes at 16/64 tiles',
    (0xe000246000, 0x340c): 'USC 0xe000249400 +c: as +4 (optimal FBC); 0 no-FBC 32x32; 0x60 linear 100x36',
    (0xeb00002000, 0x20): 'VDM viewport/scissor W<<16', (0xeb00002000, 0x24): 'VDM H<<16',
    (0xeb00002000, 0x30): 'VDM W<<16', (0xeb00002000, 0x34): 'VDM H<<16',
    (0xeb00002000, 0x48): 'VDM: constants VA >> 2', (0xeb00002000, 0x70): 'VDM: constants VA >> 3',
    (0xeb00002000, 0x78): 'VDM: draw record VA >> 2', (0xeb00002000, 0x80): 'VDM: constants VA >> 2',
}
for _o in (0x20, 0x40, 0x50, 0x80, 0x90): NAMES[(0xda0001f000, _o)] = 'PDS data: DMA source VA (low 32)'
TARGET = {0xe00024a000, 0xec00000000, 0xf000010000, 0xf040010000, 0xf040011000, 0xf040031000, 0x8000395000, 0xda0003f000,
          0xda0001f000, 0x8000375000, 0x8000020000, 0xe000246000, 0xeb00002000}


def w32(b):
    return struct.unpack('<%dI' % (len(b) // 4), b[:len(b) // 4 * 4])


def pair(B0, B):
    """BASE va -> (RUN va, RUN data). Same address and length first; the rest in address order per heap."""
    out = {va: (va, B[va]) for va in B0 if va in B and len(B[va]) == len(B0[va])}  # same address and length
    used = {v for v, _ in out.values()}
    r0 = sorted(va for va in B0 if va not in out); r1 = sorted(va for va in B if va not in used)
    for h in {va >> 32 for va in r0}:
        a = [v for v in r0 if v >> 32 == h]; b = [v for v in r1 if v >> 32 == h]
        if len(a) == len(b):
            for x, y in zip(a, b): out[x] = (y, B[y])
    return out


def logparts(p):
    r = {'img': []}
    for l in open(p):
        m = re.match(r'CMD 130.10 (\S+) size=(\d+) (\w+)', l)
        if m: r[m.group(1)] = bytes.fromhex(m.group(3))
        for key, pre, n in (('ctxF', 'PTR 130.13 +16 ', 0x78), ('ctxG', 'PTR 130.13 +32 ', 0xf8), ('TDM', 'PTR 137.4 +40 ', 56)):
            if l.startswith(pre) and key not in r: r[key] = bytes.fromhex(l.split()[-1])[:n]
        m = re.search(r'BR 6\.8 in=\d+ out=\d+ IN=(\w+)', l)
        if m:
            b = bytes.fromhex(m.group(1)); f = int.from_bytes(b[0:8], 'little')
            if f >> 56 == 0x29: r['img'].append((f, int.from_bytes(b[8:16], 'little')))
    return r


def diff(where, a, b, label, cap=64):
    a, b = w32(a), w32(b); idx = [i for i in range(min(len(a), len(b))) if a[i] != b[i]]
    if len(idx) > cap:
        print('  %-14s %d words differ (pixel data or a rebuilt buffer; not listed)' % (label, len(idx)))
    else:
        for i in idx: print('  %-14s +%05x %08x -> %08x  %s' % (label, 4 * i, a[i], b[i], NAMES.get((where, 4 * i), '?')))
    if len(a) != len(b): print('  %-14s length %d -> %d words' % (label, len(a), len(b)))
    return len(idx)


def main():
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import capmap
    full = '--all' in sys.argv; copy = '--copy' in sys.argv
    args = [x for x in sys.argv[1:] if x not in ('--all', '--copy')]
    if len(args) < 3: sys.exit(__doc__)
    d, base = args[0], args[1]; ext = '.map' if copy else '.map.ta3d'
    get = lambda n: (logparts('%s/%s.log' % (d, n)), capmap.gpu_buffers('%s/%s.log' % (d, n), '%s/%s%s' % (d, n, ext)))
    L0, B0 = get(base)
    for run in args[2:]:
        L, B = get(run); P = pair(B0, B)
        print('== %s vs %s' % (run, base))
        print('  images %s -> %s' % (' '.join('%x/%x' % i for i in L0['img']), ' '.join('%x/%x' % i for i in L['img'])))
        n = 0
        for k in ('TA', '3D', 'ctxF', 'ctxG', 'TDM'):
            if k in L0 and k in L: n += diff(k, L0[k], L[k], k)
        for va in sorted(B0):
            if va not in P: print('  %x: nothing to pair with in %s' % (va, run)); continue
            vb, y = P[va]
            if vb != va: print('  %x moved to %x (%x -> %x bytes)' % (va, vb, len(B0[va]), len(y)))
            if full or va in TARGET or vb != va: n += diff(va, B0[va], y, '%x' % va)
        paired = {v for v, _ in P.values()}
        for vb in sorted(set(B) - paired): print('  %x (%x bytes): only in %s' % (vb, len(B[vb]), run))
        print('  %d changed words' % n)


if __name__ == '__main__':
    main()
