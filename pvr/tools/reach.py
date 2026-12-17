#!/usr/bin/env python3
"""Which bytes of the va.bin buffers a compute job can reach, by following the pointers offline.

  reach.py VA_BIN [MASK...]

Roots: FW command (+0x18 stream, +0x20, +0x30), context data (CDM_* registers, pds.py CTX_NAMES).
Followed: stream blocks (K1/K2 PDS heap offsets, K0 data size x4 words), PDS code up to its end
(dout ... end at the last word, or halt?), each DOUT D (sbase .. + 4 x bsize), DOUT U (USC address,
stored >> 2) up to the USC end group 1c030080 (pvr/ISA-NOTES.md), DOUT W of data words (address-like).
Then a search, in every reached byte, for any encoding of an address inside each unreached buffer
(full 64 bit, low 32 bit, heap offset, >>2, >>3, >>4 of the address and of the heap offset).
For each MASK: which reached ranges it lacks. The FW command buffers (0x8000056000, 0x8000023000)
and the stream (va.bin 21) are written by rawcompute, not taken from va.bin.
Measured = present in the dump; 'can reach' = the walk above (inferred where the walk uses inferred
decodes: halt?, jump?, the USC end group).
"""
import struct
import sys
import os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pds  # noqa: E402

PDS, USC = pds.PDS_HEAP, pds.USC_HEAP
STREAM = 0x8000371000
CTX = [0x00010330, 0x00010301, 0x81000083, 0, 0x000103b0, 0x000103a1, 0x80400081, 0, 0x000103f0, 0x000103c0,
       0x00010380, 0x00010351, 0x00010430, 0x00010400]
HEAPS = [0x8000, 0x8000000000, 0xb800000000, 0xda00000000, 0xe000000000, 0xe900000000, 0xeb00000000, 0xec00000000,
         0xec40000000, 0xed00000000, 0xee00000000, 0xef00000000, 0xf000000000, 0xf200000000, 0xfa00000000, 0xfa40000000]


def bufs_of(path):
    d = open(path, 'rb').read()
    i, r = 0, []
    while i < len(d):
        va, sz, fl = struct.unpack_from('<QQQ', d, i)
        i += 24
        r.append((va, sz, fl, d[i:i + sz]))
        i += sz
    return r


class Walk:
    def __init__(self, B):
        self.B = B
        self.hits = {}  # index -> set of (start, end, why)
        self.used = set()  # values the walk itself followed as pointers (low 32 bits)

    def idx(self, a):
        for k, (va, sz, fl, b) in enumerate(self.B):
            if va <= a < va + sz:
                return k
        return None

    def words(self, a, n):
        k = self.idx(a)
        va, sz, fl, b = self.B[k]
        return list(struct.unpack_from('<%dI' % n, b, a - va))

    def mark(self, a, n, why):
        k = self.idx(a)
        if k is None:
            print('  NOT IN va.bin: %#x +%#x (%s)' % (a, n, why))
            return False
        self.hits.setdefault(k, set()).add((a - self.B[k][0], a - self.B[k][0] + n, why))
        return True

    def pds_prog(self, code, data, ndata, why):
        """code/data: GPU addresses. Returns the decoded program words."""
        ws = []
        for w in self.words(code, 32):
            if w == 0:  # as pds.program_at: programs seen so far end before the first zero word
                break
            ws.append(w)
            if w == 0xd2800000 and len(ws) > 2:  # halt? at the end (index 1 in jump-over programs)
                break
        self.mark(code, 4 * len(ws), why + ' PDS code')
        self.mark(data, 4 * ndata, why + ' PDS data (%d words)' % ndata)
        dw = self.words(data, ndata)
        for w in ws:
            if w >> 28 != 0xf:
                continue
            s0, s1, dst = (w >> 3) & 0x7f, (w >> 10) & 0xff, w & 7
            if s0 >= 64:
                continue
            if 2 * s0 + 1 >= ndata or s1 // 2 >= ndata:
                print('  %s: %08x reads past the %d data words' % (why, w, ndata))
                continue
            v = dw[2 * s0] | dw[2 * s0 + 1] << 32
            c = dw[s1 // 2]
            self.used.add(v & 0xffffffff)
            if dst == 0:
                a, n = v & 0xffffffffff, (c & 0xfff) * 4
                self.mark(a, n, why + ' DOUT D %d words' % (n // 4))
            elif dst == 2:
                self.usc(USC + ((v & 0xffffffff) << 2), why + ' DOUT U')
        return ws

    def usc(self, a, why):
        n = 0
        for w in self.words(a, 256):
            n += 4
            if w == 0x8000031c:  # bytes 1c 03 00 80
                break
        self.mark(a, n, why + ' USC code to end group')

    def run(self):
        s = self.words(STREAM, 48)
        for b in range(6):
            k0, k1, k2 = s[8 * b:8 * b + 3]
            if not (k0 or k1 or k2):
                break
            self.pds_prog(PDS + (k2 & ~0xf), PDS + (k1 & ~0xf), 4 * ((k0 >> 1) & 0x3f), 'stream block %d' % b)
        # context programs (run on store/resume/terminate)
        for i, name in ((0, 'ctx store'), (4, 'ctx terminate'), (8, 'ctx resume'), (10, 'ctx store B'), (12, 'ctx resume B')):
            code, data = PDS + (CTX[i] & ~0xf), PDS + (CTX[i + 1] & ~0xf)
            ndata = 4 * (CTX[2] & 0x3f) if i == 0 else 4 * (CTX[6] & 0x3f) if i == 4 else 12
            self.pds_prog(code, data, ndata, name)


def encodings(a, heap):
    off = a - heap
    out = {a & 0xffffffff: 'low32', off: 'heap offset'} if off < 1 << 32 else {a & 0xffffffff: 'low32'}
    for sh in (2, 3, 4):
        out[(a >> sh) & 0xffffffff] = 'addr>>%d' % sh
        if off < 1 << 34:
            out[off >> sh] = 'offset>>%d' % sh
    return out


SMALL = 0x8000  # > the largest buffer that starts within 0x1000 of a heap base (va.bin 15, 0x6000)


def search(W, targets):
    """Look for any encoding of an address inside target buffers in all reached non-code bytes (word-aligned).
    Skipped: USC code (instruction bits match anything), values below SMALL (small integers such as sizes and
    flags would 'point' into every buffer that starts at a heap base or is small; such hits are ambiguous and only
    counted), and values the walk already followed as pointers to another buffer."""
    found = []
    W.ambiguous = 0
    for k, rs in W.hits.items():
        va, sz, fl, b = W.B[k]
        for s, e, why in rs:
            if 'USC code' in why:
                continue
            for o in range(s, min(e, sz) - 3, 4):
                x = struct.unpack_from('<I', b, o)[0]
                if x in W.used:
                    continue
                if x < SMALL:
                    W.ambiguous += x != 0
                    continue
                x64 = struct.unpack_from('<Q', b, o)[0] if o + 8 <= sz else None
                for t in targets:
                    tva, tsz = W.B[t][0], W.B[t][1]
                    heap = max(h for h in HEAPS if h <= tva)
                    if x64 is not None and tva <= x64 < tva + tsz:
                        found.append((t, k, o, 'full64', why))
                    for gran, label in ((4, 'addr>>2'), (8, 'addr>>3'), (16, 'addr>>4')):
                        if x and tva <= x * gran < tva + tsz and (x * gran) >> 32:
                            found.append((t, k, o, label + ' (no heap)', why))
                        if x and tva <= heap + x * gran < tva + tsz:
                            found.append((t, k, o, 'offset>>%d' % {4: 2, 8: 3, 16: 4}[gran], why))
                    if x and tva <= heap + x < tva + tsz:
                        found.append((t, k, o, 'heap offset', why))
                    if x and (tva & 0xffffffff) <= x < (tva & 0xffffffff) + tsz:
                        found.append((t, k, o, 'low32', why))
    return found


def main(a):
    B = bufs_of(a[0])
    W = Walk(B)
    W.run()
    print('Reached (va.bin index: byte ranges inside the buffer):')
    for k in sorted(W.hits):
        va, sz, fl, b = B[k]
        print('  %2d %#x size %#x flags %#x' % (k, va, sz, fl))
        for s, e, why in sorted(W.hits[k]):
            print('      +%#06x..+%#06x  %s' % (s, e, why))
    reached = set(W.hits)
    unreached = [k for k in range(len(B)) if k not in reached and B[k][2] == 0x333 and B[k][0] != STREAM]
    print('Not reached (0x333 buffers): %s' % unreached)
    f = search(W, unreached)
    print('Encodings of unreached buffers inside reached PDS data/code, DMA sources (USC code, pointers already followed and'
          ' values < %#x skipped; %d non-zero small words skipped): %d' % (SMALL, W.ambiguous, len(f)))
    for t, k, o, how, why in f:
        print('  -> %d found in %d +%#x as %s (%s)' % (t, k, o, how, why))
    for m in a[1:]:
        m = int(m, 0)
        lack = sorted(k for k in reached if k != 21 and not m >> k & 1)
        print('mask %#x lacks reached buffers %s' % (m, lack or 'none'))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
