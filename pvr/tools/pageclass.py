#!/usr/bin/env python3
"""Refuse a rawtex input that lacks a page class a passing rawtex input has.

  pageclass.py NEW_DIR REF_DIR...   (tri_va.bin each; exit 1 if NEW lacks a class)

REF: rawtex inputs that passed on the phone (hm_asm2's a2, the k03full present base). A fixed-place page (outside the
general allocator range 0x8000300000..0x8100000000: driver page 0, record page, PDS/USC heaps, VDM, 0xed table,
image/sampler state, PM meta 0xfa00002000, ...) that every REF has must exist in NEW, with the flags of one of the REFs
(the two passing inputs differ in bit 31 of 0x8000022000 / 0x8000120000). Copy-path pages (flags 0x331) are exempt:
rawtex makes no copy. vb_rawtex (2026-12-17) lacked the PM meta page: target untouched. Pages only in NEW are listed. Vendor data in the inputs: never into the repository.
"""
import struct, sys, os


def recs(d):
    b = open(os.path.join(d, 'tri_va.bin'), 'rb').read()
    o, r = 0, {}
    while o < len(b):
        va, n, fl = struct.unpack_from('<QQQ', b, o)
        r[va] = (n, fl)
        o += 24 + n
    return r


def general(va):
    return 0x8000300000 <= va < 0x8100000000


def main(new, *refs):
    Rs, N = [recs(r) for r in refs], recs(new)
    common = set.intersection(*[{v for v, (n, fl) in R.items() if not general(v) and fl != 0x331} for R in Rs])
    bad = []
    for va in sorted(common):
        fls = {R[va][1] for R in Rs}
        if va not in N:
            bad.append('missing page %#x (%#x bytes, flags %s)' % (va, Rs[0][va][0], '/'.join('%#x' % f for f in fls)))
        elif N[va][1] not in fls:
            bad.append('page %#x flags %#x, the passing inputs have %s' % (va, N[va][1], '/'.join('%#x' % f for f in fls)))
    R = Rs[0]
    for va in sorted(set(N) - set(R)):
        if not general(va):
            print('only in the new input: %#x (flags %#x)' % (va, N[va][1]))
    for x in bad:
        print('REFUSED', x)
    print('%s: %d fixed-place pages checked, %s' % (new, len(common), 'ok' if not bad else 'REFUSED'))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main(*sys.argv[1:]))
