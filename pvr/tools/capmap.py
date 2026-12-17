#!/usr/bin/env python3
"""GPU addresses for the CPU dumps of fulllog_gfx (NAME.map = dump at the last submit, NAME.map.ta3d = at 130.10).

The dumps hold CPU addresses only. The log holds, per allocation, the PMR handle and the GPU address (6.8 + 6.16 or
6.31/6.33, see allocs.py), and after each dump the /proc/self/maps lines, whose renderD128 file offset is PMR << 12.
So CPU address -> PMR -> GPU address, with no content matching.

usage: capmap.py LOG DUMP      prints GPU va, size, non-zero words
as module: gpu_buffers(LOG, DUMP) -> {gpu_va: bytes}
"""
import re, struct, sys


def allocs(log):
    """pmr -> GPU va (first mapping seen)."""
    out = {}; pend = {}; res = None; resv = {}
    for l in open(log):
        m = re.search(r'IOCTL .* BR (\d+)\.(\d+) in=\d+ out=\d+ IN=([0-9a-f]*) .*OUT=([0-9a-f]*)', l)
        if not m: continue
        g, f, i, o = int(m.group(1)), int(m.group(2)), bytes.fromhex(m.group(3)), bytes.fromhex(m.group(4))
        u = lambda b, a, n=8: int.from_bytes(b[a:a + n], 'little')
        if (g, f) == (6, 8): pend[u(o, 8)] = u(i, 8)
        elif (g, f) == (6, 16): out.setdefault(u(i, 32), u(i, 0))
        elif (g, f) == (6, 31): res = u(i, 0); resv[u(o, 0)] = res
        elif (g, f) == (6, 33) and res is not None:
            # +16 reservation, +28 first PMR page, +32 page index in the reservation: va of PMR page 0
            out.setdefault(u(i, 8), resv.get(u(i, 16), res) + (u(i, 32, 4) - u(i, 28, 4)) * 4096)
    return out


def maps_block(log, ta3d):
    """CPU start -> file offset, from the MAPS lines that follow the wanted dump."""
    blocks = []; cur = None
    for l in open(log):
        if l.startswith('SUBMIT_DUMP'):
            cur = {}; blocks.append((l.strip() == 'SUBMIT_DUMP_TA3D', cur)); continue
        m = re.match(r'MAPS ([0-9a-f]+)-[0-9a-f]+ \S+ ([0-9a-f]+) .*renderD', l)
        if m and cur is not None: cur[int(m.group(1), 16)] = int(m.group(2), 16)
    sel = [b for t, b in blocks if t] if ta3d else [b for t, b in blocks if not t]
    return sel[-1] if sel else {}


def load_dump(p):
    d = open(p, 'rb').read(); o = 0; B = []
    while o + 16 <= len(d):
        a, ln = struct.unpack('<QQ', d[o:o + 16]); o += 16; B.append((a, d[o:o + ln])); o += ln
    return B


def gpu_buffers(log, dump):
    pmr_va = allocs(log); mp = maps_block(log, dump.endswith('.ta3d')); out = {}
    for a, x in load_dump(dump):
        off = mp.get(a)
        if off is None: continue
        va = pmr_va.get(off >> 12)
        if va is not None: out[va] = x
    return out


if __name__ == '__main__':
    for va, x in sorted(gpu_buffers(sys.argv[1], sys.argv[2]).items()):
        print(hex(va), hex(len(x)), sum(1 for i in range(0, len(x), 4) if x[i:i + 4] != b'\0\0\0\0'))
