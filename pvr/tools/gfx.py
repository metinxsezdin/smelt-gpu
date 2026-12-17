#!/usr/bin/env python3
"""Helpers for the captri captures (vadump_gfx .va.ta3d files: u64 va, u64 size, u64 flags, data).
usage: gfx.py DUMP find HEXWORD...      addresses where these consecutive u32 words occur
       gfx.py DUMP words ADDR [N]       N u32 words at ADDR
       gfx.py DUMP list                 buffers
       gfx.py DUMP scan                 Rogue-VDM-like INDEX_LIST headers (type 3 in bits 29-31) followed by count 3
"""
import struct, sys
def load(p):
    d = open(p, 'rb').read(); o = 0; B = []
    while o < len(d):
        va, ln, fl = struct.unpack('<QQQ', d[o:o + 24]); o += 24; B.append((va, ln, fl, d[o:o + ln])); o += ln
    return B
def words(B, a, n):
    for va, ln, fl, x in B:
        if va <= a < va + ln: return list(struct.unpack('<%dI' % n, x[a - va:a - va + 4 * n].ljust(4 * n, b'\0')))
    return None
def main():
    B = load(sys.argv[1]); cmd = sys.argv[2]
    if cmd == 'list':
        for va, ln, fl, x in B: print(hex(va), hex(ln), hex(fl), sum(1 for i in range(0, ln, 4) if x[i:i + 4] != b'\0' * 4))
    elif cmd == 'words':
        a = int(sys.argv[3], 16); n = int(sys.argv[4]) if len(sys.argv) > 4 else 16; w = words(B, a, n)
        for i in range(0, n, 8): print(hex(a + 4 * i), ' '.join('%08x' % v for v in w[i:i + 8]))
    elif cmd == 'find':
        pat = b''.join(struct.pack('<I', int(h, 16)) for h in sys.argv[3:])
        for va, ln, fl, x in B:
            i = x.find(pat)
            while i >= 0: print(hex(va + i)); i = x.find(pat, i + 1)
    elif cmd == 'scan':
        for va, ln, fl, x in B:
            w = struct.unpack('<%dI' % (ln // 4), x)
            for i in range(len(w) - 4):
                if w[i] >> 29 == 3 and 3 in w[i + 1:i + 4]: print(hex(va + 4 * i), ' '.join('%08x' % v for v in w[i:i + 6]))
main()
