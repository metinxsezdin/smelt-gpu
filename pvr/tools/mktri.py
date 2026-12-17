#!/usr/bin/env python3
"""Make the two input files of rawtri from captri captures.

usage: mktri.py FULLLOG VADUMP OUTDIR
FULLLOG: log of fulllog_gfx.so (baseline), VADUMP: vadump_gfx.so dump of the same run type at the 137.4 copy.
Writes OUTDIR/tri.cmd (fragment context 0x78, geometry context 0xf8, TA 176, 3D 584, TDM 56 bytes) and
OUTDIR/tri_va.bin (the dump, unchanged). Both hold vendor data: do not commit them.
"""
import os, shutil, sys
log, va, out = sys.argv[1:4]
want = [('PTR 130.13 +16 ', 0x78), ('PTR 130.13 +32 ', 0xf8), ('CMD 130.10 TA ', 176), ('CMD 130.10 3D ', 584), ('PTR 137.4 +40 ', 56)]
got = {}
for l in open(log):
    for p, n in want:
        if l.startswith(p):
            b = bytes.fromhex(l.split()[-1])
            if len(b) < n: sys.exit('%s: only %d bytes' % (p, len(b)))
            if p in got: sys.exit('%s: more than one' % p)
            got[p] = b[:n]
if len(got) != 5: sys.exit('missing: %s' % [p for p, _ in want if p not in got])
os.makedirs(out, exist_ok=True)
open(os.path.join(out, 'tri.cmd'), 'wb').write(b''.join(got[p] for p, _ in want))
shutil.copyfile(va, os.path.join(out, 'tri_va.bin'))
