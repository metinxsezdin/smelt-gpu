#!/usr/bin/env python3
"""Make rawtri inputs (tri.cmd, tri_va.bin) for another target size from the 32x32 baseline, using the size
formulas of TARGET-NOTES.md. Optionally compare the result with a vendor capture of that size.

usage: mksize.py IN_DIR W H OUT_DIR [--check LOG MAP]
IN_DIR   holds the 32x32 baseline tri.cmd and tri_va.bin (tools/mktri.py output; vendor data, keep out of the repo)
W H      new size. Only W == H, multiples of 32, are backed by measurements (32 and 64); others are refused
         unless --force (the allocation padding and the w/h order of the fields are not settled).
OUT_DIR  receives tri.cmd and tri_va.bin (vendor data, do not commit).
--check LOG MAP   fulllog_gfx log and its dump taken at the copy submit (NAME.log, NAME.map) of a vendor run of
         that size: prints right/total words for tri.cmd and for every buffer of tri_va.bin (buffers matched to the
         dump by size and content), and lists the wrong words.

Not handled (rawtri itself): rawtri.c has the 32x32 addresses, image size and pixel check compiled in; a run at
another size also needs those changed.
"""
import struct, sys

PARTS = [('ctxF', 0x78), ('ctxG', 0xf8), ('TA', 176), ('3D', 584), ('TDM', 56)]
IMAGE = 0x800036f000          # colour target VA in the baseline (6.31/6.33 mapping)
MOVE_FROM = 0x8000371000      # everything of heap 0x80 from here on is allocated after the image [meas]
MOVE_TO = 0x8000400000
BASE = 32


def page(n): return (n + 0xfff) & ~0xfff


def read_cmd(p):
    b = open(p, 'rb').read(); o = 0; r = {}
    for k, n in PARTS: r[k] = list(struct.unpack('<%dI' % (n // 4), b[o:o + n])); o += n
    if o != len(b): sys.exit('tri.cmd: %d bytes, expected %d' % (len(b), o))
    return r


def write_cmd(p, r):
    open(p, 'wb').write(b''.join(struct.pack('<%dI' % len(r[k]), *r[k]) for k, _ in PARTS))


def read_va(p):
    d = open(p, 'rb').read(); o = 0; B = []
    while o + 24 <= len(d):
        va, ln, fl = struct.unpack('<QQQ', d[o:o + 24]); o += 24
        B.append([va, ln, fl, list(struct.unpack('<%dI' % (ln // 4), d[o:o + ln]))]); o += ln
    return B


def write_va(p, B):
    open(p, 'wb').write(b''.join(struct.pack('<QQQ', va, ln, fl) + struct.pack('<%dI' % len(w), *w) for va, ln, fl, w in B))


def f32(x): return struct.unpack('<I', struct.pack('<f', x))[0]
def fl(u): return struct.unpack('<f', struct.pack('<I', u))[0]


def generate(cmd, B, W, H):
    # [inf, one point] every allocation after the image grows by page(w*h*4) - page(32*32*4): the image itself (data +
    # one header page), the SPM buffer and the vendor's second w*h*4 image. 64x64: 3 * 0x3000 = 0x9000 [meas].
    # Allocation order after the image [meas, allocs.py]: SPM buffer (w*h*4), vertex buffer (1 page), readback buffer
    # (w*h*4, then one free page), constants and the rest. Each moves by the growth of what lies before it.
    grow = page(W * H * 4) - page(BASE * BASE * 4); delta = 3 * grow
    lo, hi = MOVE_FROM & 0xffffffff, MOVE_TO & 0xffffffff

    def mv(v):  # v: full or low-32 address in [MOVE_FROM, MOVE_TO)
        o = v & 0xffffffff
        return v + (grow if o < 0x372000 else 2 * grow if o < 0x375000 else 3 * grow)
    rec = {b[0]: b for b in B}

    def reloc_list(w, raw=True, sh=(), need_hi=True):
        for i in range(len(w)):
            v = w[i]
            if raw and lo <= v < hi and (not need_hi or (i + 1 < len(w) and w[i + 1] & 0xff == 0x80)): w[i] = mv(v)
            for s in sh:
                if lo >> s <= v < hi >> s: w[i] = mv(v << s) >> s
    # Buffers that move.
    for b in B:
        if MOVE_FROM <= b[0] < MOVE_TO: b[0] = mv(b[0])
    # References: 64-bit pointers (low word, then a word whose low byte is 0x80 = bits 32-39) anywhere [meas: PDS data
    # 0xda0001f000, 0x8000020d88, texture state 0xf040010000 +0x28, TDM stream 0x8000395000 +0x9c];
    # >> 2 and >> 3 forms only where measured (VDM stream, the state record at 0x8000020d80).
    for b in B: reloc_list(b[3])
    reloc_list(rec[0xeb00002000][3], raw=False, sh=(2, 3))
    reloc_list(rec[0x8000020000][3], raw=False, sh=(3,))
    reloc_list(cmd['TDM'])
    # Size words [meas, square only: order of w and h not settled].
    sz = (W - 1) | (H - 1) << 16
    cmd['TA'][0x84 // 4] = sz; cmd['3D'][0x68 // 4] = sz; cmd['3D'][0x6c // 4] = sz
    for o, v in ((0x100, W - 1), (0x104, H - 1), (0x10c, W - 1)): cmd['3D'][o // 4] = v
    # Floats: k/size and k*size [meas: exponent only]. x/y assignment guessed.
    for o, n, inv in ((0x74, W, 1), (0x78, H, 1), (0x7c, W, 1), (0x80, H, 1), (0x84, W, 0), (0x88, H, 0)):
        v = fl(cmd['3D'][o // 4]); cmd['3D'][o // 4] = f32(v * BASE / n if inv else v * n / BASE)
    # +0xf8 top byte: two nibbles; 32 -> a5, 64 -> c6. Fits lo = log2, hi = 2*log2 (or bits 29-31 = log2).
    L = max(W, H).bit_length() - 1
    cmd['3D'][0xf8 // 4] = (cmd['3D'][0xf8 // 4] & 0x00ffffff) | (L << 24) | ((2 * L) << 28)
    # VDM viewport/scissor: size << 16 [meas].
    v = rec[0xeb00002000][3]
    for o, n in ((0x20, W), (0x24, H), (0x30, W), (0x34, H)): v[o // 4] = n << 16
    # Constants: tiles - 1 (32x32 tiles inferred), size/2 floats, +0x194 (two points only).
    c = rec[0x8000375000][3]
    tx, ty = (W + 31) // 32, (H + 31) // 32
    c[0x128 // 4] = 0x80000000 | (tx - 1); c[0x12c // 4] = ty - 1
    for o, n in ((0x130, W), (0x134, H), (0x138, W), (0x13c, H)): c[o // 4] = f32(n / 2)
    c[0x194 // 4] = 0 if tx * ty == 1 else 0x00040001        # [meas] 1 tile: 0, 2x2 tiles: 0x40001; others unknown
    # USC code at 0xe000249400 (+0x3404/+0x340c of 0xe000246000): 0x40 (32) / 0x10 (64) in bits 4-7 [meas, 2 points].
    u = rec[0xe000246000][3]
    nib = {32: 0x4, 64: 0x1}.get(max(W, H))
    if nib is None: print('warning: USC word for size %d unknown, kept' % max(W, H))
    else:
        for o in (0x3404, 0x340c): u[o // 4] = (u[o // 4] & ~0xf0) | nib << 4
    # SPM texture states: (A-1) at bits 27-40, (B-1) at bits 42-55 of the 64-bit word [meas, square only].
    # TDM-time buffers (they exist only in the dump at the copy): the copy's source texture state 0xf040031000 (same
    # layout) and the TDM stream (+0x8c, +0x90, +0x98, +0xac, +0xb0 = size - 1, order not settled) [meas].
    ts = [b for b in B if b[0] == 0x8000395000 + delta]
    if ts:
        for o, n in ((0x8c, W), (0x90, H), (0x98, W), (0xac, W), (0xb0, H)): ts[0][3][o // 4] = n - 1
    for base, o in ((0xf040010000, 0x20), (0xf040011000, 0), (0xf040031000, 0)):
        if base not in rec: continue
        t = rec[base][3]; q = t[o // 4] | t[o // 4 + 1] << 32
        q &= ~((0x3fff << 27) | (0x3fff << 42)); q |= (W - 1) << 27 | (H - 1) << 42
        t[o // 4], t[o // 4 + 1] = q & 0xffffffff, q >> 32
    return cmd, B


def check(cmd, B, log, mp, ref_cmd=None, ref_B=None):
    import re
    truth = {}
    for l in open(log):
        m = re.match(r'CMD 130.10 (\S+) size=(\d+) (\w+)', l)
        if m and m.group(1) in ('TA', '3D'): truth[m.group(1)] = bytes.fromhex(m.group(3))
        for k, pre, n in (('ctxF', 'PTR 130.13 +16 ', 0x78), ('ctxG', 'PTR 130.13 +32 ', 0xf8), ('TDM', 'PTR 137.4 +40 ', 56)):
            if l.startswith(pre) and k not in truth: truth[k] = bytes.fromhex(l.split()[-1])[:n]
    R = T = 0; bad = []
    skip = {('TA', 0xa0)}  # sync prim FW address: set by rawtri per run
    for k, n in PARTS:
        t = struct.unpack('<%dI' % (n // 4), truth[k][:n])
        for i, (a, b) in enumerate(zip(cmd[k], t)):
            if (k, 4 * i) in skip: continue
            T += 1; R += a == b
            if a != b: bad.append('%s +%03x got %08x want %08x' % (k, 4 * i, a, b))
    print('tri.cmd: %d / %d words right (TA +0xa0 excluded)' % (R, T))
    sys.path.insert(0, __import__('os').path.dirname(__file__)); import capmap
    G = capmap.gpu_buffers(log, mp); R2 = T2 = 0; unmatched = 0
    for va, ln, fl_, w in B:
        if va not in G or len(G[va]) != ln:
            unmatched += 1; print('  %x (%x bytes): not in the dump%s' % (va, ln, '' if va not in G else ' with this size')); continue
        y = struct.unpack('<%dI' % (ln // 4), G[va]); r = sum(1 for p, q in zip(w, y) if p == q); R2 += r; T2 += len(w)
        for i, (p, q) in enumerate(zip(w, y)):
            if p != q: bad.append('%x +%05x got %08x want %08x' % (va, 4 * i, p, q))
    print('tri_va.bin: %d / %d words right in %d buffers found in the dump (%d not found)' % (R2, T2, len(B) - unmatched, unmatched))
    for x in bad[:60]: print('  WRONG', x)
    if len(bad) > 60: print('  ... %d more' % (len(bad) - 60))
    return R + R2, T + T2


def main():
    a = sys.argv[1:]; force = '--force' in a; a = [x for x in a if x != '--force']
    chk = None
    if '--check' in a:
        i = a.index('--check'); chk = a[i + 1:i + 3]; a = a[:i] + a[i + 3:]
    if len(a) != 4: sys.exit(__doc__)
    ind, W, H, out = a[0], int(a[1], 0), int(a[2], 0), a[3]
    if not force and (W != H or W % 32 or W < 32 or W > 64):
        sys.exit('size %dx%d is not backed by measurements (only 32x32 and 64x64); --force to try' % (W, H))
    cmd = read_cmd(ind + '/tri.cmd'); B = read_va(ind + '/tri_va.bin')
    cmd, B = generate(cmd, B, W, H)
    import os; os.makedirs(out, exist_ok=True)
    write_cmd(out + '/tri.cmd', cmd); write_va(out + '/tri_va.bin', B)
    print('wrote %s/tri.cmd and %s/tri_va.bin for %dx%d' % (out, out, W, H))
    if chk: check(cmd, B, chk[0], chk[1])


if __name__ == '__main__':
    main()
