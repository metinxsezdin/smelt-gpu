#!/usr/bin/env python3
"""Inputs for rawtex (pvr/rawtex.c) from a cap6-style linear-host texture capture (TEXTURE-NOTES 13).

usage: mkrawtex.py CMDBASE VA_TA3D OUT      CMDBASE: fulllog .log of the same run (k02L), or mkown lin dir (old)
                                             VA_TA3D: vadump2 dump at the 130.10 kick (e.g. cap6/out/k02_linhost.va.ta3d)
       mkrawtex.py --sets OUT               writes OUT/*.set (our own words) and OUT/expect.txt
Writes OUT/tri.cmd and OUT/tri_va.bin (vendor data: never commit). Every changed word is checked against its old value.

tri.cmd: mkown lin's (w3 base, linear target 3D +0xf8) with the three PDS data pointers of a textured render
(3D +0x54/+0x1d0/+0x1e8 = the w3 value + 0x10: the texture DMA adds one 16-byte block; k00L has the same +0x10 against
its own layout) [inf, no k02 log]. tri_va.bin: the dump, with the linear-target words of TARGET-NOTES 6.5 (mkown --linear)
and the FBC header page zeroed.
"""
import os, struct, sys
sys.path.insert(0, os.path.dirname(__file__))

def recs(f):
    d = open(f, 'rb').read(); i = 0; o = []
    while i < len(d):
        va, sz, fl = struct.unpack_from('<QQQ', d, i); i += 24; o.append([va, sz, fl, bytearray(d[i:i + sz])]); i += sz
    return o

def setw(r, off, old, new):
    got = struct.unpack_from('<I', r[3], off)[0]
    if got != old: sys.exit('0x%x+0x%x is %08x, expected %08x' % (r[0], off, got, old))
    struct.pack_into('<I', r[3], off, new)

# (buffer, offset, old, new): linear 32x32 target without the copy (TARGET-NOTES 6.5; mkown --linear) [meas for w3 lin].
LINEAR = [(0xe000246000, 0x340c, 0x80004420, 0x80004400),   # USC 0x249400 +c: texture run has 0x20 (w3 0x40); linear 0x00 [guess for this run]
          (0xe00024a000, 0x0, 0x0000019c, 0x2520019c), (0xe00024a000, 0x4, 0x80000400, 0x80000478), (0xe00024a000, 0xc, 0x80004420, 0x80004480),
          (0xf040011000, 0x0, 0xf8060299, 0xf806029c), (0xf040011000, 0x8, 0x00000000, 0x0036f000), (0xf040011000, 0xc, 0x40002000, 0x4007c080),
          (0xf040011000, 0x1c, 0x00020000, 0x00000000)]
CMD3D = 0x78 + 0xf8 + 176

def cmd_from_log(log):
    """tri.cmd parts from a fulllog log (as mktri.py; first 130.13/130.10 packets), TDM part zero."""
    want = [('PTR 130.13 +16 ', 0x78), ('PTR 130.13 +32 ', 0xf8), ('CMD 130.10 TA ', 176), ('CMD 130.10 3D ', 584)]; got = {}
    for l in open(log):
        for p, n in want:
            if l.startswith(p) and p not in got: got[p] = bytes.fromhex(l.split()[-1])[:n]
    if len(got) != 4: sys.exit('log lacks a command')
    return bytearray(b''.join(got[p] for p, _ in want) + bytes(56))

def build(base, va, out):
    """base: a .log of the same run (preferred: exact commands) or mkown lin's folder (old [inf] form)."""
    if base.endswith('.log'):
        c = cmd_from_log(base)
        if struct.unpack_from('<I', c, CMD3D + 0xf8)[0] != 0xa55a2108: sys.exit('3D +0xf8 is not the compressed-target form')
        struct.pack_into('<I', c, CMD3D + 0xf8, 0x001a2100)          # linear target (TARGET-NOTES 6.5)
    else:
        c = bytearray(open(os.path.join(base, 'tri.cmd'), 'rb').read())
        for off in (0x54, 0x1d0, 0x1e8):
            v = struct.unpack_from('<I', c, CMD3D + off)[0]
            if v not in (0x1f070, 0x1f080, 0x1f090): sys.exit('3D +0x%x = %x: not the w3 form' % (off, v))
            struct.pack_into('<I', c, CMD3D + off, v + 0x10)
    rs = recs(va); by = {r[0]: r for r in rs}
    for b, off, old, new in LINEAR: setw(by[b], off, old, new)
    by[0xec00000000][3][:] = bytes(len(by[0xec00000000][3]))   # FBC header: unused by a linear target (mkown lin)
    os.makedirs(out, exist_ok=True)
    open(os.path.join(out, 'tri.cmd'), 'wb').write(c)
    with open(os.path.join(out, 'tri_va.bin'), 'wb') as o:
        for r in rs: o.write(struct.pack('<QQQ', r[0], r[1], r[2])); o.write(bytes(r[3]))
    print('wrote %s: %d records' % (out, len(rs)))

def f32(x): return struct.unpack('<I', struct.pack('<f', x))[0]

def sets(out):
    """Our own words. Builders: texstate.py (sampled_image, sampler). Coordinates = the DMA'd constants at 0x8000376100."""
    import texstate as ts
    img = ts.sampled_image(4, 4, 0x8000371000, pitch=16)   # 8 words at 0xf000010020
    smp_rep = ts.sampler()                                                                # nearest, repeat
    smp_clu = ts.sampler(u=2, w=0)                                                         # clamp to edge in U
    VIMG = [0x1806029c, 0x00000c00, 0x00371000, 0x4000c080, 0, 0, 0, 0]                          # k02's entry (expected = ours)
    VSMP = [0x00000fff, 0, 2, 0]
    C = 0x8000376100; base = [f32(0.375), f32(0.625)]
    def rec(a, old, new): return '%x %x %s %s' % (a, len(old), ' '.join('%x' % w for w in old), ' '.join('%x' % w for w in new))
    S = {
      'own_img': [rec(0xf000010020, VIMG, img), rec(0xf04000ffe0, VSMP, smp_rep), rec(C, base, [f32(0.625), f32(0.875)])],
      'own_clamp': [rec(0xf000010020, VIMG, img), rec(0xf04000ffe0, VSMP, smp_clu), rec(C, base, [f32(1.375), f32(0.625)])],
    }
    E = {'ctl_lin': 'hash fff157c5 (SP/mkown/lin, rawtri)', 'k02rep': '0xff4e5030 texel (1,2)',
         'own_img': '0xff597050 texel (2,3); 0xff4e5030 = coordinates not taken; other = pitch/size wrong',
         'own_clamp': '0xff5e5070 texel (3,2) (clamp); 0xff4e5030 = repeat still (address mode bits not read)'}
    os.makedirs(out, exist_ok=True)
    for n, l in S.items(): open(os.path.join(out, n + '.set'), 'w').write('# %s\n%s\n' % (E[n], '\n'.join(l)))
    open(os.path.join(out, 'expect.txt'), 'w').write(''.join('%s: %s\n' % kv for kv in E.items()))
    print('own words: image', ' '.join('%08x' % w for w in img), 'equal to k02:', img == VIMG, '| sampler', smp_rep == VSMP)

if __name__ == '__main__':
    a = sys.argv[1:]
    if a[:1] == ['--sets']: sets(a[1])
    elif len(a) == 3: build(*a)
    else: print(__doc__); sys.exit(2)
