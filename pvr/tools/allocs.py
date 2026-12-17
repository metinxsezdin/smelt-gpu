#!/usr/bin/env python3
"""List GPU allocations in a fulllog capture: seq, 6.8 flags, size, annotation string, mapped VA (6.16 or 6.31/6.33), PMR.
usage: allocs.py LOG"""
import re, sys
ann = {}; pend = None; out = []; resv = {}; rbase = None
for l in open(sys.argv[1]):
    m = re.match(r'PTR 6\.8 \+24 0x[0-9a-f]+ ([0-9a-f]+)', l)
    if m: ann['cur'] = bytes.fromhex(m.group(1)).split(b'\0')[0].decode('latin1'); continue
    m = re.search(r'^(\d+) \d+ IOCTL .* BR (\d+)\.(\d+) in=\d+ out=\d+ IN=([0-9a-f]*) .*OUT=([0-9a-f]*)', l)
    if not m: continue
    seq, g, f, i, o = int(m.group(1)), int(m.group(2)), int(m.group(3)), bytes.fromhex(m.group(4)), bytes.fromhex(m.group(5))
    u = lambda b, a, n=8: int.from_bytes(b[a:a + n], 'little')
    if (g, f) == (6, 8): pend = [seq, hex(u(i, 0)), hex(u(i, 8)), ann.pop('cur', '?'), None, u(o, 8)]; out.append(pend)
    elif (g, f) == (6, 16):
        for p in out:
            if p[5] == u(i, 32) and p[4] is None: p[4] = hex(u(i, 0))
    elif (g, f) == (6, 31): rbase = u(i, 0); resv[u(o, 0)] = rbase
    elif (g, f) == (6, 33):
        # in: +8 PMR, +16 reservation, +24 page count, +28 first PMR page, +32 page index in the reservation
        va = resv.get(u(i, 16), rbase) + (u(i, 32, 4) - u(i, 28, 4)) * 4096   # GPU va of PMR page 0
        for p in out:
            if p[5] == u(i, 8) and p[4] is None: p[4] = hex(va) + '(x)'
    elif (g, f) == (6, 15) and pend and pend[4] is None: pend[4] = hex(u(i, 0)) + '(resv)'
for p in out: print(p[0], p[1], p[2], repr(p[3]), p[4], 'pmr=0x%x' % p[5])
