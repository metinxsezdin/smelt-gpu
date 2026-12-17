#!/usr/bin/env python3
"""Every word gfxreach reaches in REF (outside the driver page-0 buffers) must be equal in OURS.

  reachdiff.py REF_DIR OURS_DIR      (each with tri.cmd and tri_va.bin; exit 1 if a reached word differs)

REF is an input that passed on the phone; OURS one built from our parts (smelt-cmd assemble.rs). Page-0 buffers are an
external input of both and are skipped. Vendor data in the inputs: never into the repository.
"""
import struct, sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gfxreach as G  # noqa: E402

P0 = {0x8000000000, 0x8000021000, 0x8000022000, 0x8000120000, 0xda00000000, 0xe000000000, 0xf000000000}


def main(ref, ours):
    cmd = open(os.path.join(ref, 'tri.cmd'), 'rb').read()
    R = G.bufs_of(os.path.join(ref, 'tri_va.bin'))
    A = {va: b for va, sz, fl, b in G.bufs_of(os.path.join(ours, 'tri_va.bin'))}
    g = G.G(R, cmd)
    g.render()
    bad = 0
    for k, (va, sz, fl, b) in enumerate(R):
        if va in P0:
            continue
        for s, e, kind, why in g.hits.get(k, []):
            for o in range(s & ~3, min(e, sz), 4):
                x = struct.unpack_from('<I', b, o)[0]
                y = struct.unpack_from('<I', A[va], o)[0] if va in A and o + 4 <= len(A[va]) else None
                if x != y:
                    bad += 1
                    if bad <= 40:
                        print('%#x: ref %08x ours %s (%s: %s)' % (va + o, x, '%08x' % y if y is not None else 'missing', kind, why))
    print('%d reached words differ' % bad)
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main(*sys.argv[1:3]))
