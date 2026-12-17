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
    ('TA', 0x84): 'size (w-1)|(h-1)<<16 (order not settled)',
    ('TA', 0xa0): 'sync prim FW address (per run)',
    ('3D', 0x68): 'size (w-1)|(h-1)<<16', ('3D', 0x6c): 'size (w-1)|(h-1)<<16',
    ('3D', 0x74): 'float k/size', ('3D', 0x78): 'float k/size', ('3D', 0x7c): 'float k/size',
    ('3D', 0x80): 'float k/size', ('3D', 0x84): 'float k*size', ('3D', 0x88): 'float k*size',
    ('3D', 0xf8): 'packed: top byte follows log2(size)',
    ('3D', 0x100): 'w-1 or h-1', ('3D', 0x104): 'w-1 or h-1', ('3D', 0x10c): 'w-1 or h-1',
    ('TDM', 0x18): 'TDM stream address (moves with the allocations)',
    (0xec00000000, 0): 'FBC state table entry 0: (colour VA >> 8) | 1', (0xec00000000, 4): 'FBC entry 0: format/layout word',
    (0xec00000000, 0x10): 'FBC entry 1: (VA >> 8) | 1', (0xec00000000, 0x14): 'FBC entry 1: format/layout word',
    (0xf040010000, 0x24): 'SPM tex state: (A-1) bits 27-40, (B-1) bits 42-55 of the 64-bit word at +0x20',
    (0xf040010000, 0x28): 'SPM tex state: SPM buffer VA (low 32)',
    (0xf040011000, 4): 'SPM tex state 2: size fields (as above, word at +0)',
    (0xf040031000, 4): 'copy source tex state: size fields (word at +0)',
    (0x8000020000, 0xd80): 'state record: constants VA >> 3', (0x8000020000, 0xd88): 'state record: constants VA (low 32)',
    (0x8000375000, 0x128): 'tiles-1 (x?) | 0x80000000', (0x8000375000, 0x12c): 'tiles-1 (y?)',
    (0x8000375000, 0x130): 'float size/2 (viewport scale)', (0x8000375000, 0x134): 'float size/2',
    (0x8000375000, 0x138): 'float size/2', (0x8000375000, 0x13c): 'float size/2',
    (0x8000375000, 0x194): '0 for 1 tile, 0x40001 for 2x2 tiles (unknown)',
    (0x8000375000, 0x1d0): 'end-of-tile word (PDS DMA to the EOT program)',
    (0x8000395000, 0x8c): 'TDM: size-1', (0x8000395000, 0x90): 'TDM: size-1', (0x8000395000, 0x98): 'TDM: size-1',
    (0x8000395000, 0x9c): 'TDM: destination VA (low 32), +0xa0 low byte = bits 32-39',
    (0x8000395000, 0xac): 'TDM: size-1', (0x8000395000, 0xb0): 'TDM: size-1',
    (0xe000246000, 0x3404): 'USC code at 0xe000249400 (program nobody known starts)',
    (0xe000246000, 0x340c): 'USC code at 0xe000249400',
    (0xeb00002000, 0x20): 'VDM viewport/scissor size<<16', (0xeb00002000, 0x24): 'VDM size<<16',
    (0xeb00002000, 0x30): 'VDM size<<16', (0xeb00002000, 0x34): 'VDM size<<16',
    (0xeb00002000, 0x48): 'VDM: constants VA >> 2', (0xeb00002000, 0x70): 'VDM: constants VA >> 3',
    (0xeb00002000, 0x78): 'VDM: draw record VA >> 2', (0xeb00002000, 0x80): 'VDM: constants VA >> 2',
}
for _o in (0x20, 0x40, 0x50, 0x80, 0x90): NAMES[(0xda0001f000, _o)] = 'PDS data: DMA source VA (low 32)'
TARGET = {0xec00000000, 0xf000010000, 0xf040010000, 0xf040011000, 0xf040031000, 0x8000395000, 0xda0003f000,
          0xda0001f000, 0x8000375000, 0x8000020000, 0xe000246000, 0xeb00002000}


def w32(b):
    return struct.unpack('<%dI' % (len(b) // 4), b[:len(b) // 4 * 4])


def pair(B0, B):
    """BASE va -> (RUN va, RUN data). Same address first; the rest in address order within each heap."""
    out = {va: (va, B[va]) for va in B0 if va in B}
    r0 = sorted(va for va in B0 if va not in B); r1 = sorted(va for va in B if va not in B0)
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
