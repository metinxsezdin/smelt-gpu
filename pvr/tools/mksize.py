#!/usr/bin/env python3
"""Make rawtri inputs (tri.cmd, tri_va.bin) for another target size, tiling and format from the 32x32 optimal rgba8
baseline, using the rules of TARGET-NOTES.md section 6. Optionally compare with vendor captures.

usage: mksize.py IN_DIR W H OUT_DIR [--linear] [--bgra8] [--fitonly] [--strict] [--check LOG MAP]... [--checkva VA]...
IN_DIR   holds the 32x32 baseline tri.cmd and tri_va.bin (tools/mktri.py output; vendor data, keep out of the repo)
W H      new size, 1..4096 (rules fitted on 32..256; see the [fit]/[guess] marks).
--linear linear (uncompressed) target: no FBC table, image address in the target's image state, stride field.
--bgra8  B8G8R8A8 instead of R8G8B8A8.
--nofbc  optimal (twiddled) but uncompressed, as the vendor does for storage=1 or mutable=1 [meas 32x32 only].
--fitonly use only what was learned from the fit runs (r02 r07 s01 s02 s04 s05 s07 s08 s10 s11): drops the table
         entries read from the held-out runs s03, s06, s13 (USC words for 16/64 tiles, linear USC +0xc of 100x36,
         FBC nibble at 256) and uses the +0x84 constant fitted without s13. For the held-out score.
--keeplayout keep every baseline address (rawtri's compiled-in layout); only sizes whose image and readback fit
         the baseline windows (e.g. 32x32 linear). Output then differs from the vendor's in addresses only.
--strict refuse when a rule is a [guess] (warnings).
OUT_DIR  receives tri.cmd and tri_va.bin (vendor data, do not commit).
--check LOG MAP  fulllog_gfx log + dump at the copy submit (NAME.log, NAME.map) of a vendor run with the same
         arguments: right/total for tri.cmd and for every buffer of tri_va.bin found in the dump.
--only VA,VA..   with --checkva: score only these buffers (hex GPU addresses).
--checkva VA     vadump_gfx dump (NAME.va) of a vendor run with the same arguments: right/total over every buffer.

Not handled (rawtri itself): rawtri.c has the 32x32 image size, pixel check and readback layout compiled in.
"""
import struct, sys

PARTS = [('ctxF', 0x78), ('ctxG', 0xf8), ('TA', 176), ('3D', 584), ('TDM', 56)]
IMAGE = 0x800036f000          # colour target VA: first heap-0x80 allocation of the run, does not move [meas]
BASE = 32

# USC words 0xe000249400 +0/+4/+8/+c (= 0xe000246000 +0x3400..) by number of 32x32 tiles [meas, table only]:
# +4/+c low byte 0x40 >> log2(tiles) up to 8 tiles; 16 and 64 tiles change +0 and +8 too (another form).
USC_TILES = {1: (0x0000019c, 0x80000440, 0x6520019c, 0x80004440), 2: (0x0000019c, 0x80000420, 0x6520019c, 0x80004420),
             4: (0x0000019c, 0x80000410, 0x6520019c, 0x80004410), 8: (0x0000019c, 0x80000408, 0x6520019c, 0x80004408),
             16: (0x4000019c, 0x80000400, 0x0128019c, 0x80004400), 64: (0x0400019c, 0x80000400, 0x6128019c, 0x80004400)}
HELD_TILES = {16, 64}                      # learned from s03, s06
# Linear: +c differs from +4 [meas]: 32x32 -> 0x00 (s08), 100x36 -> 0x60 (s13). Rule unknown.
USC_LINEAR_C = {(32, 32): 0x80004400, (100, 36): 0x80004460}
HELD_LINEAR = {(100, 36)}
# Linear USC +0/+8 by padded size (Wp, Hp) [meas cap12, cap16; table only, frozen before the blind runs]; +4 is
# 0x80000400 | (0x40 >> log2(Wp*Hp/1024)) (0 from 16 units on); +c the rule below. Optimal/FBC keeps USC_TILES.
# Linear USC +0/+8 by EXACT size [meas s08 s13 cap12 cap16 fit+blind]; +8 is not a function of the padded size.
USC_LINEAR_08 = {(32, 32): (0x0000019c, 0x6520019c), (100, 36): (0x0000019c, 0x6520019c), (64, 64): (0x0000019c, 0x6520019c), (128, 128): (0x4000019c, 0x6520019c), (256, 32): (0x0000019c, 0x6520019c), (32, 256): (0x0000019c, 0x6520019c), (96, 48): (0x0000019c, 0x6520019c), (64, 32): (0x0000019c, 0x6520019c), (1080, 2410): (0x0800019c, 0x44e0019c), (200, 120): (0x2000019c, 0x0128019c), (48, 80): (0x0000019c, 0x6520019c), (1024, 1024): (0x0080019c, 0x25a0019c), (1024, 512): (0x0100019c, 0x24a0019c), (160, 32): (0x0000019c, 0x6520019c), (192, 32): (0x0000019c, 0x6520019c), (2048, 2048): (0x0010019c, 0x2530019c), (2048, 1024): (0x0040019c, 0x2560019c), (224, 32): (0x0000019c, 0x6520019c), (256, 256): (0x0400019c, 0x2128019c), (32, 192): (0x0000019c, 0x6520019c), (512, 512): (0x0020019c, 0x2480019c), (512, 256): (0x0008019c, 0x2528019c), (720, 1280): (0x0040019c, 0x6588019c), (1024, 768): (0x0080019c, 0x2580019c), (1080, 1920): (0x0010019c, 0x4560019c), (1440, 3120): (0x0800019c, 0x4098019c), (2400, 1080): (0x0800019c, 0x44e0019c), (300, 300): (0x0020019c, 0x0528019c), (640, 480): (0x0100019c, 0x4088019c)}
C84 = struct.unpack('<f', struct.pack('<I', 0x3dbb67b2))[0]
K84, K84_FIT = 10.92820011, 10.928199958801269   # 3D +0x84/+0x88 = f32(K * n) [fit]; K84_FIT without s13


def page(n): return (n + 0xfff) & ~0xfff
def fbc_units(W, H):
    """FBC entry 0 = (image VA >> 8) + this [fit: 1 up to 64 KiB padded (s01-s05, capsz 104x32 280x12); exact powers
    of two padded >> 16 (s06 256x256 only); otherwise the FBC header in 256-byte units, page(padded / 256) >> 8
    (capsz 164x164 174x174 512x224 200x440 202x442 780x1740 832x1792, cap21 1080x2410)]."""
    P = p2(W) * p2(H) * 4
    if P <= 0x10000: return 1
    if (W, H) == (p2(W), p2(H)): return P >> 16
    return page(P // 256) >> 8
# Address bit -> word bit. High half (+0, +8): bits 16..25; low byte (+4, +c): bits 12..15.
SCAT_HI = {16: 14, 17: 13, 18: 10, 19: 3, 20: 5, 21: 8, 22: 7, 23: 6, 24: 4, 25: 11}
SCAT_LO = {12: 6, 13: 5, 14: 4, 15: 3}
def scat(x, m): return sum(1 << b for a, b in m.items() if x >> a & 1)
def usc_spm_words(size, spm):
    """USC 0xe000249400 +0/+4/+8/+c from the SPM size and address [fit: cap2 s01-s16, cap12, cap16 fit+blind]."""
    return [scat(size, SCAT_HI) << 16 | 0x019c, 0x80000400 | scat(size, SCAT_LO),
            scat(spm, SCAT_HI) << 16 | 0x019c, 0x80004400 | scat(spm, SCAT_LO)]
def rup(n, m): return (n + m - 1) // m * m
def p2(n): return 1 << max(0, (n - 1).bit_length())
def clog2(n): return max(0, (n - 1).bit_length())
def f32(x): return struct.unpack('<I', struct.pack('<f', x))[0]
def fl(u): return struct.unpack('<f', struct.pack('<I', u))[0]


def layout(W, H, linear, fbc=True, fitonly=False):
    """Heap-0x80 addresses after the image [fit: r02 r07 s01 s02 s04 s05 s08].
    Optimal: image padded to powers of two (rounding to 32 fits the same runs) + one page (FBC header).
    Linear: rowPitch = W*4, no header. The SPM buffer keeps the padded size even for linear (s13).
    Readback buffer W*H*4; the next allocation follows at page(W*H*4 + 1)."""
    Wp, Hp = p2(W), p2(H)
    a = {'image': IMAGE}
    # FBC header page(padded / 256) [fit: one page up to 1024x1024 padded; 0x20000 at 2048x4096, cap21 single_opt_1080x2410]
    a['spm'] = IMAGE + (page(W * 4 * H) if linear else page(Wp * Hp * 4) + (page(Wp * Hp * 4 // 256) if fbc else 0))
    a['vert'] = a['spm'] + page(Wp * max(Hp, 32) * 4)   # SPM buffer: height at least 32 [fit capsz 280x12, 74x6, 76x8]
    a['rb'] = a['vert'] + 0x1000
    a['const'] = a['rb'] + page(W * H * 4 + 1)
    # 256x256 (64 tiles): one more 0x1000 vendor allocation (flags 0x80000333, unreferenced, not dumped) lies between
    # the constants and the TDM stream [meas s06; threshold between 16 and 64 tiles a guess]. Matters only for
    # equality with vendor captures, not for rawtri.
    # [fit cap16, frozen before the blind runs] After the constants: (1) when 8 * tiles > 0xf00 a 0x0500..0103
    # buffer of page(8 * tiles) that TA +0x10 / 3D +0x90 point to (instead of 0x8000122100); (2) when
    # max(Wp, Hp) >= 256 a 0x80000333 buffer of page(max(Wp, Hp)^2 / 64), unreferenced (s06's "extra page").
    t = ((W + 31) // 32) * ((H + 31) // 32)
    m = max(Wp, Hp)
    n = -(-((W + 31) // 32) // 4) * 4 * (-(-((H + 31) // 32) // 4) * 4)   # [after blind: axes rounded up to 4]
    a['ta'] = page(8 * n) if 8 * n > 0xf00 else 0
    a['extra'] = page(m * m // 64) if m >= 256 else 0
    if fitonly: a['ta'] = a['extra'] = 0
    a['tabuf'] = a['const'] + 0x20000
    a['tdm'] = a['const'] + 0x20000 + a['ta'] + a['extra']
    a['end'] = a['tdm'] + 0x20000
    return a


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
        va, ln, fl_ = struct.unpack('<QQQ', d[o:o + 24]); o += 24
        B.append([va, ln, fl_, list(struct.unpack('<%dI' % (ln // 4), d[o:o + ln]))]); o += ln
    return B


def write_va(p, B):
    open(p, 'wb').write(b''.join(struct.pack('<QQQ', va, ln, f) + struct.pack('<%dI' % len(w), *w) for va, ln, f, w in B))


def generate(cmd, B, W, H, linear=False, bgra=False, fitonly=False, warn=print, nofbc=False, keep=False):
    fbc_on = not (linear or nofbc)
    A0, A1 = layout(BASE, BASE, False), layout(W, H, linear, fbc_on, fitonly)
    if keep:  # rawtri's fixed layout: image window 0x2000 at IMAGE, nothing moves (the GPU needs no vendor layout)
        if A1['spm'] - IMAGE > A0['spm'] - IMAGE or page(W * H * 4 + 1) > 0x2000:
            raise SystemExit('--keeplayout: %dx%d does not fit rawtri\'s 0x2000 image and readback windows' % (W, H))
        A1 = A0
    keys = ['spm', 'vert', 'rb', 'const', 'tdm']
    lo, hi = A0['spm'] & 0xffffffff, A0['end'] & 0xffffffff

    def mv(v):  # full or low-32 address inside a moving region of the baseline
        o = v & 0xffffffff
        for k, nk in zip(keys, keys[1:] + ['end']):
            if A0[k] & 0xffffffff <= o < A0[nk] & 0xffffffff: return v + A1[k] - A0[k]
        return v
    rec = {b[0]: b for b in B}

    def reloc(w, raw=True, sh=()):
        for i in range(len(w)):
            v = w[i]
            if raw and lo <= v < hi and i + 1 < len(w) and w[i + 1] & 0xff == 0x80: w[i] = mv(v)
            for s in sh:
                if lo >> s <= v < hi >> s: w[i] = mv(v << s) >> s
    for b in B:
        if A0['spm'] <= b[0] < A0['end']: b[0] = mv(b[0])
    # 64-bit pointers (low word, then a word whose low byte is 0x80) anywhere; >> 2 / >> 3 forms where measured.
    for b in B: reloc(b[3])
    reloc(rec[0xeb00002000][3], raw=False, sh=(2, 3))
    reloc(rec[0x8000020000][3], raw=False, sh=(3,))
    reloc(cmd['TDM'])
    if A1.get('ta'):  # [fit cap16] TA +0x10 / 3D +0x90 point to the grown buffer (offset 0)
        for part, o in (('TA', 0x10), ('3D', 0x90)):
            assert cmd[part][o // 4] == 0x00122100 and cmd[part][o // 4 + 1] & 0xff == 0x80, part
            cmd[part][o // 4] = A1['tabuf'] & 0xffffffff

    # Render size words [meas s05 vs s13]: optimal rounds up to 8 (+0x68, floats), 16 (+0x100/+0x104) and a power
    # of two (+0x10c); linear uses the exact size. Low half / first of a pair = width [meas s01, s02].
    W8, H8 = (W, H) if linear else (rup(W, 8), rup(H, 8))
    W16, H16 = (W, H) if linear else (rup(W, 16), rup(H, 16))
    sz = (W8 - 1) | (H8 - 1) << 16
    cmd['TA'][0x84 // 4] = sz
    d = cmd['3D']
    d[0x68 // 4] = d[0x6c // 4] = sz
    d[0x100 // 4] = H16 - 1; d[0x104 // 4] = W16 - 1
    d[0x10c // 4] = (W if linear else p2(W)) - 1      # linear: W-1 = rowPitch/4 - 1 (not separable here)
    for o, n in ((0x74, W8), (0x7c, W8), (0x78, H8), (0x80, H8)):
        d[o // 4] = f32(fl(d[o // 4]) * BASE / n)       # k/n [meas, bit exact on all runs]
    k = K84_FIT if fitonly else K84
    # [fit 2026-12-17: 17 distinct n in all captures incl. capsz 174x174] f32(n / C), C = f32 0x3dbb67b2 (0.0915064);
    # the old f32(K * n) was one ulp off at n = 176. fitonly keeps the old multiply for the held-out score.
    if fitonly: d[0x84 // 4] = f32(k * W8); d[0x88 // 4] = f32(k * H8)
    else: d[0x84 // 4] = f32(W8 / C84); d[0x88 // 4] = f32(H8 / C84)
    # 3D +0xf8/+0xfc as one 64-bit word [meas]: bits 24-27 clog2(W), 29-32 clog2(H) (0 for linear); bit 22 twiddled
    # (clear for linear); bit 3 FBC on (clear for linear, storage, mutable); rgba8 bit 17, bgra8 bit 11.
    q = d[0xf8 // 4] | d[0xfc // 4] << 32
    q &= ~((0xf << 24) | (0xf << 29) | (1 << 22) | (1 << 3) | (1 << 17) | (1 << 11))
    if not linear: q |= clog2(W) << 24 | clog2(H) << 29 | 1 << 22
    if fbc_on: q |= 1 << 3
    q |= (1 << 11) if bgra else (1 << 17)
    d[0xf8 // 4], d[0xfc // 4] = q & 0xffffffff, q >> 32
    # VDM viewport/scissor [meas]: exact W << 16 at +0x20/+0x30, H << 16 at +0x24/+0x34.
    v = rec[0xeb00002000][3]
    for o, n in ((0x20, W), (0x24, H), (0x30, W), (0x34, H)): v[o // 4] = n << 16
    # Constants [meas]: 32x32 tiles of the exact size; floats W/2, W/2, H/2, H/2; +0x194 = (ty-1) | (tx-1) << 18.
    c = rec[0x8000375000][3]          # rec is keyed by baseline addresses
    tx, ty = (W + 31) // 32, (H + 31) // 32
    c[0x128 // 4] = 0x80000000 | (tx - 1); c[0x12c // 4] = ty - 1
    for o, n in ((0x130, W), (0x134, W), (0x138, H), (0x13c, H)): c[o // 4] = f32(n / 2)
    c[0x194 // 4] = (ty - 1) | (tx - 1) << 18
    # USC words at 0xe000249400 [rule, fit 2026-12-17 after cap16 blind]: two instructions holding the SPM buffer's
    # size page(Wp*Hp*4) (+0/+4) and address (+8/+c), bits scattered by usc_spm_words. Covers optimal, nofbc, linear.
    u = rec[0xe000246000][3]
    words = usc_spm_words(page(p2(W) * p2(H) * 4), A1['spm'])
    u[0x3400 // 4:0x3410 // 4] = words
    # USC words at 0xe00024a000 (program of 3D +0x54) [meas s08 s10 s11 s12 s13]: +0/+4/+c change, size-independent,
    # when there is no FBC (linear, storage, mutable).
    if not fbc_on:
        p = rec[0xe00024a000][3]; p[0], p[1], p[3] = 0x2520019c, 0x80000478, 0x80004480
    # TDM stream [meas]: +0x8c H-1, +0x90 W-1, +0x98 W-1, +0xac W-1, +0xb0 H-1 (exact size, also linear).
    ts = rec.get(0x8000395000)
    if ts:
        for o, n in ((0x8c, H), (0x90, W), (0x98, W), (0xac, W), (0xb0, H)): ts[3][o // 4] = n - 1
    # Texture/image states [meas]: 64-bit word, (W-1) bits 27-40, (H-1) bits 42-55, exact size.
    for base, o in ((0xf040010000, 0x20), (0xf040011000, 0), (0xf040031000, 0)):
        if base not in rec: continue
        t_ = rec[base][3]; q = t_[o // 4] | t_[o // 4 + 1] << 32
        q &= ~((0x3fff << 27) | (0x3fff << 42)); q |= (W - 1) << 27 | (H - 1) << 42
        t_[o // 4], t_[o // 4 + 1] = q & 0xffffffff, q >> 32
    # Target image state 0xf040011000 and copy source 0xf040031000 [meas s07 s08 s10 s12 s13]: +0 bits 0-2 layout
    # (1 twiddled, 4 linear); +8 VA low 32 (0 with FBC); +0xc 0x40000000 | VA bits 32-39 | (rowPitch/4-1) << 14 for
    # linear, | 0x2000 with FBC; +0x1c 0x20000 with FBC. bgra8 (target state only): +0 bit 7 -> bit 13, +0x10 = 0x100.
    for base in (0xf040011000, 0xf040031000):
        if base not in rec: continue
        t_ = rec[base][3]
        if linear:
            t_[0] = (t_[0] & ~7) | 4; t_[3] = 0x40000000 | (IMAGE >> 32) | (W - 1) << 14
        elif not fbc_on: t_[3] = 0x40000000 | (IMAGE >> 32)
        if not fbc_on: t_[2] = IMAGE & 0xffffffff; t_[7] = 0
        if bgra and base == 0xf040011000: t_[0] = (t_[0] & ~0x80) | 0x2000; t_[4] = 0x100
    # FBC state table [meas]: entry 0 = (VA >> 8) | 1 (| 4 at 256x256, s06), format word bit 18 = rgba8.
    fbc = rec.get(0xec00000000)
    if fbc:
        if not fbc_on: B.remove(fbc)
        else:
            # (VA >> 8) + padded size in 64 KiB units, at least 1 [fit: 1 up to 128x128, 4 at 256x256 (s06),
            # 0x200 at 2048x4096 padded (cap21 single_opt_1080x2410)]
            fbc[3][0] = (IMAGE >> 8 & 0xffffffff) + fbc_units(W, H)
            if bgra: fbc[3][1] &= ~(1 << 18)
    return cmd, B


def check_log(cmd, B, log, mp, base=None):
    import re, os
    truth = {}
    for l in open(log):
        m = re.match(r'CMD 130.10 (\S+) size=(\d+) (\w+)', l)
        if m and m.group(1) in ('TA', '3D'): truth[m.group(1)] = bytes.fromhex(m.group(3))
        for k, pre, n in (('ctxF', 'PTR 130.13 +16 ', 0x78), ('ctxG', 'PTR 130.13 +32 ', 0xf8), ('TDM', 'PTR 137.4 +40 ', 56)):
            if l.startswith(pre) and k not in truth: truth[k] = bytes.fromhex(l.split()[-1])[:n]
    R = T = CR = CT = 0; bad = []
    for k, n in PARTS:
        t = struct.unpack('<%dI' % (n // 4), truth[k][:n])
        for i, (a, b) in enumerate(zip(cmd[k], t)):
            if (k, 4 * i) == ('TA', 0xa0): continue   # sync prim FW address: set by rawtri per run
            T += 1; R += a == b
            if base and base[0][k][i] != b: CT += 1; CR += a == b
            if a != b: bad.append('%s +%03x got %08x want %08x' % (k, 4 * i, a, b))
    print('tri.cmd: %d / %d words right (TA +0xa0 excluded)%s' % (R, T, '; changed from the baseline: %d / %d' % (CR, CT) if base else ''))
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import capmap
    R2, T2, bad2 = cmp_bufs(B, capmap.gpu_buffers(log, mp), 'dump', base)
    report(bad + bad2)
    return (R, T), (R2, T2)


def cmp_bufs(B, G, what, base=None, only=None):
    R = T = n = CR = CT = 0; bad = []; miss = []
    for va, ln, _, w in B:
        if va not in G or len(G[va]) != ln: miss.append('%x' % va); continue
        if only and va not in only: continue
        y = struct.unpack('<%dI' % (ln // 4), G[va]); n += 1
        w0 = base[1].get(id(w)) if base else None
        for i, (p, q) in enumerate(zip(w, y)):
            T += 1; R += p == q
            if w0 is not None and w0[i] != q: CT += 1; CR += p == q
            if p != q: bad.append('%x +%05x got %08x want %08x' % (va, 4 * i, p, q))
    print('tri_va.bin: %d / %d words right in %d buffers found in the %s%s; not there: %s' % (R, T, n, what,
          '; changed from the baseline: %d / %d' % (CR, CT) if base else '', ' '.join(miss) or '-'))
    return R, T, bad


def check_va(B, vadump, base=None, only=None):
    G = {va: struct.pack('<%dI' % len(w), *w) for va, ln, f, w in read_va(vadump)}
    for va in sorted(set(G) - {b[0] for b in B}): print('  %x: in the vendor dump, not generated' % va)
    R, T, bad = cmp_bufs(B, G, 'va dump', base, only); report(bad)
    return R, T


def report(bad):
    for x in bad[:40]: print('  WRONG', x)
    if len(bad) > 40: print('  ... %d more' % (len(bad) - 40))


def main():
    a = sys.argv[1:]
    flags = {x for x in a if x in ('--linear', '--bgra8', '--strict', '--fitonly', '--nofbc', '--keeplayout')}
    a = [x for x in a if x not in flags]
    chk, chv = [], []; a8 = None
    if '--only' in a:
        i = a.index('--only'); a8 = a[i + 1]; a = a[:i] + a[i + 2:]
    while '--check' in a:
        i = a.index('--check'); chk.append(a[i + 1:i + 3]); a = a[:i] + a[i + 3:]
    while '--checkva' in a:
        i = a.index('--checkva'); chv.append(a[i + 1]); a = a[:i] + a[i + 2:]
    if len(a) != 4: sys.exit(__doc__)
    ind, W, H, out = a[0], int(a[1], 0), int(a[2], 0), a[3]
    lin, bgra = '--linear' in flags, '--bgra8' in flags
    if not (1 <= W <= 4096 and 1 <= H <= 4096): sys.exit('size out of range')
    warns = []
    cmd0, B0 = read_cmd(ind + '/tri.cmd'), read_va(ind + '/tri_va.bin')
    base = ({k: list(v) for k, v in cmd0.items()}, {id(b[3]): list(b[3]) for b in B0})  # for the changed-word score
    cmd, B = generate(cmd0, B0, W, H, lin, bgra, '--fitonly' in flags, warns.append, '--nofbc' in flags, '--keeplayout' in flags)
    for w in warns: print(w)
    if '--strict' in flags and warns: sys.exit('refused (--strict)')
    import os; os.makedirs(out, exist_ok=True)
    write_cmd(out + '/tri.cmd', cmd); write_va(out + '/tri_va.bin', B)
    print('wrote %s/tri.cmd and %s/tri_va.bin for %dx%d %s %s' % (out, out, W, H, 'linear' if lin else 'optimal', 'bgra8' if bgra else 'rgba8'))
    only = {int(x, 16) for x in a8.split(',')} if a8 else None
    for log, mp in chk: check_log(cmd, B, log, mp, base)
    for v in chv: check_va(B, v, base, only)


if __name__ == '__main__':
    main()
