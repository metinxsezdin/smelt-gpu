#!/usr/bin/env python3
"""Which bytes of the rawtri buffers (tri_va.bin, 31 prepared) the render can reach, and who points to each.

  gfxreach.py TRI_CMD TRI_VA_BIN [--all]     (--all: also list every reached range, not only the summary table)

Same idea as reach.py (compute), for the TA/3D render. Roots, all measured words of tri.cmd / tri_va.bin:
  TA command   +0x10 (GPU-only scratch), +0x18 (state record), +0x48/+0x50 (GPU-only scratch)
  3D command   +0x54 (PDS data: one DOUTU pair -> end-of-render USC program), +0x88..+0xa8 (scratch),
               +0x1c8/+0x1cc/+0x1d0 (background: USC descriptor, PDS code, PDS data), +0x1e0/+0x1e4/+0x1e8 (same shape,
               Rogue pds_pr_bgnd position [mesa-position guess])
  geom context 4 records of 0x38 bytes from +0x18: two 6-word blocks {1, w1, PDS code >> 4, size, PDS data, 0} and
               {word, SP program address} at +0x30/+0x34 (context store/resume, preemption only [inf, as compute])
  frag context +0x8 (64-bit address)
  VDM stream   0xeb00002000: not named by any command word (GFX-NOTES); rawtri keeps it there. Parsed with the
               VERTEX-NOTES section 3 word layout.
  TDM command  (the readback copy, a separate 137.4 job, reported apart): +0x8, +0x18 stream.
Followed: PDS code words (Volcanic DOUT, pds.py), each DOUT D source (bsize words), each DOUT U to the USC end word,
USC descriptors {exe >> 2, hi}, the state block (st+0x10 fragment PDS data, st+0x14 index into 0xed00000000 x 16 bytes:
{DOUTU block >> 4, code >> 8}), image-state words 0x04xxxxxx (index x 16 bytes in 0xf040000000, [inf]), and every
64-bit pair (low word, high byte 0x80/0xda/0xe0/0xeb/0xec/0xed/0xf0) inside reached non-code data whose value lies in a
prepared buffer (marked 'pointer?', [inf]: an address-shaped value, not a decoded field).
Output: per buffer the non-zero bytes, the reached ranges and the non-zero ranges nothing reaches.
Vendor data in the inputs: never into the repository.
"""
import struct
import sys
import os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import pds  # noqa: E402

PDS, USC, GEN = 0xda00000000, 0xe000000000, 0x8000000000
STREAM, IMGSTATE, IND = 0xeb00002000, 0xf040000000, 0xed00000000
TEXSTATE = 0xf000000000  # image entries (texstate.rs heap) [inf]
CMD = {'frag': (0, 0x78), 'geom': (0x78, 0xf8), 'TA': (0x170, 176), '3D': (0x220, 584), 'TDM': (0x468, 56)}
USC_END = (0x8000031c,)                 # 1c030080: end group (ISA-NOTES)
USC_LAST = (0x8000071c, 0x80000b1c)     # 1c070080 / 1c0b0080: last group when the next word is 0 [meas, GFX-NOTES]
HI = (0x80, 0xda, 0xe0, 0xeb, 0xec, 0xed, 0xf0)


def bufs_of(path):
    d = open(path, 'rb').read()
    i, r = 0, []
    while i < len(d):
        va, sz, fl = struct.unpack_from('<QQQ', d, i)
        i += 24
        r.append((va, sz, fl, d[i:i + sz]))
        i += sz
    return r


class G:
    def __init__(s, B, cmd):
        s.B, s.cmd = B, cmd
        s.hits = {}          # buffer index -> list of (start, end, kind, why)
        s.outside = []       # addresses not in any prepared buffer
        s.seen = set()

    def idx(s, a):
        for k, (va, sz, fl, b) in enumerate(s.B):
            if va <= a < va + sz:
                return k
        return None

    def w(s, a, n=1):
        k = s.idx(a)
        if k is None:
            return None
        va, sz, fl, b = s.B[k]
        n = min(n, (va + sz - a) // 4)
        return list(struct.unpack_from('<%dI' % n, b, a - va))

    def c(s, part, off, n=1):
        o, ln = CMD[part]
        return list(struct.unpack_from('<%dI' % n, s.cmd, o + off))

    def mark(s, a, n, kind, why):
        k = s.idx(a)
        if k is None:
            s.outside.append((a, n, why))
            return False
        s.hits.setdefault(k, []).append((a - s.B[k][0], a - s.B[k][0] + n, kind, why))
        return True

    # ---------------------------------------------------------------- followers
    def usc(s, a, why):
        if ('usc', a) in s.seen:
            return
        s.seen.add(('usc', a))
        ws = s.w(a, 512) or []
        n = 0
        for i, x in enumerate(ws):
            n += 4
            if x in USC_END or (x in USC_LAST and (i + 1 == len(ws) or ws[i + 1] == 0)):
                break
        s.mark(a, n, 'USC code', why + ' -> USC to end word')

    def usc_desc(s, a, why):
        """{exe >> 2, hi} block read as DOUTU src0 [meas shape: 0xda0001db80, 0x1d680, 0x1d780, 0x1f070]."""
        ws = s.w(a, 2)
        if not ws:
            s.outside.append((a, 8, why))
            return
        s.mark(a, 8, 'PDS data', why + ' (USC descriptor %08x %08x)' % tuple(ws))
        s.usc(USC + (ws[0] << 2), why)
        if (s.w(a + 0x20) or [0])[0] == 0xf4001002:   # dout.U end: the PDS code that starts it [meas: u14, GFXOWN-NOTES]
            s.mark(a + 0x20, 4, 'PDS code', why + ' (dout.U at descriptor + 0x20)')

    def pds_prog(s, code, data, why, preload=0, ndata=None):
        key = ('pds', code, data)
        if key in s.seen:
            return
        s.seen.add(key)
        ws = []
        for x in s.w(code, 32) or []:
            if x == 0:
                break
            ws.append(x)
            if x >> 28 == 0xf and (x >> 26) & 1:     # DOUT ... end
                break
            if x == 0xd2800000 and len(ws) > 2:
                break
        s.mark(code, 4 * len(ws), 'PDS code', why + ' PDS code (%d words)' % len(ws))
        need = 0
        for x in ws:
            if x >> 30 == 0 and (x >> 4) & 7 == 1:   # vertex fetch (pds.rs Op::Fetch): base, ctrl pair -> binding
                base, ctrl = (x >> 7) & 0xf, x & 0xf
                i0, ic = 2 * base - preload, 2 * ctrl - preload
                need = max(need, i0 + 2, ic + 2)
                dw = s.w(data, max(i0 + 2, ic + 2))
                dq = dw[ic + 1] >> 1
                bd = s.w(data, 2 * dq - preload + 3)
                b0 = bd[2 * dq - preload] | bd[2 * dq - preload + 1] << 32
                size = bd[2 * dq - preload + 2]
                need = max(need, 2 * dq - preload + 3)
                s.mark(b0 & 0xffffffffff, size, 'DMA source', why + ' vertex fetch binding (%#x bytes)' % size)
                continue
            if x >> 28 != 0xf:
                continue
            s0, s1, dst = (x >> 3) & 0x7f, (x >> 10) & 0xff, x & 7
            if s0 >= 64:
                need = max(need, s1 // 2 + 1 - preload)
                continue
            i0, i1 = 2 * s0 - preload, s1 // 2 - preload
            need = max(need, i0 + 2, i1 + 1)
            dw = s.w(data, max(i0 + 2, i1 + 1))
            v, cw = dw[i0] | dw[i0 + 1] << 32, dw[i1]
            if dst == 0:
                s.mark(v & 0xffffffffff, 4 * (cw & 0xfff), 'DMA source', why + ' DOUT D %d words -> ao %d' % (cw & 0xfff, (cw >> 13) & 0x1fff))
                s.data_ptrs(v & 0xffffffffff, 4 * (cw & 0xfff), why + ' DMA data')
            elif dst == 2:
                s.usc(USC + ((v & 0xffffffff) << 2), why + ' DOUT U')
            elif dst == 1:
                s.ptr(v, why + ' DOUT W value')
        if ws and not any(x >> 28 == 0xf for x in ws):
            need = 0
        s.mark(data, 4 * max(need, ndata or 0, 1), 'PDS data', why + ' PDS data')

    def douti_block(s, e, why):
        a = PDS + e[3]
        nd = ((e[2] >> 22) & 0x1f) * 4
        if nd == 0:
            w = s.w(a, 64) or []
            i = 0
            while i + 1 < len(w):
                last = (w[i + 1] >> 31) & 1
                i += 2
                if last:
                    break
            nd = (i + 3) & ~3
        if nd:
            s.mark(a, 4 * nd, 'PDS data', why + ' data (%d words)' % nd)
        cw = s.w(a + 4 * nd, 32) or []
        n = 0
        for x in cw:
            if x == 0:
                break
            n += 1
            if x >> 28 == 0xf and (x >> 26) & 1:
                break
            if x == 0xd2800000 and n > 2:
                break
        s.mark(a + 4 * nd, 4 * max(n, 1), 'PDS code', why + ' code (%d words)' % n)

    def ptr(s, v, why):
        a = v & 0xffffffffff
        if (a >> 32) in HI and s.idx(a) is not None:
            s.mark(a, 4, 'pointer?', why + ' -> %#x' % a)
            return True
        if (a >> 32) in HI and a & 0xffffffff:
            s.outside.append((a, 0, why))
        return False

    def data_ptrs(s, a, n, why):
        ws = s.w(a, n // 4) or []
        for i in range(0, len(ws)):
            lo, hi = ws[i], (ws[i + 1] if i + 1 < len(ws) else 0)
            if (hi & ~0xff) == 0 and hi in HI and lo:
                s.ptr(lo | hi << 32, why + ' +%#x' % (4 * i))
            if lo >> 24 == 0x04 and lo & 0xffffff:       # image-state index word (0x04001100, 0x04003100)
                st = IMGSTATE + ((lo & 0xffffff) << 4)
                s.mark(st, 0x28, 'state', why + ' +%#x image-state word %08x -> %#x [inf]' % (4 * i, lo, st))
                # The word before it, in a fragment DMA source (phone_present: {image index, sampler word}): an image
                # entry index x 16 bytes in 0xf000000000, then the texture the entry names (linear RGBA8, w*h*4 [inf]).
                p = ws[i - 1] if i > 0 else 0
                if 0 < p < 0x100000 and s.w(TEXSTATE + (p << 4), 4):
                    e = TEXSTATE + (p << 4)
                    s.mark(e, 0x20, 'state', why + ' +%#x image entry index %#x -> %#x [inf]' % (4 * (i - 1), p, e))
                    w0, w1, w2, w3 = s.w(e, 4)
                    tw = (w0 >> 27 | (w1 & 0x3ff) << 5) + 1
                    th = (w1 >> 10 & 0x3fff) + 1
                    tex = w2 | (w3 & 0xff) << 32
                    if (tex >> 32) in HI and s.w(tex, 1):
                        s.mark(tex, tw * th * 4, 'texture', why + ' image entry %#x -> %dx%d texture %#x [inf]' % (e, tw, th, tex))

    # ---------------------------------------------------------------- roots
    def render(s):
        ta = lambda o: s.c('TA', o, 2)
        for o in (0x10, 0x48, 0x50):
            lo, hi = ta(o)
            s.ptr(lo | hi << 32, 'TA +%#x' % o)
        lo, hi = ta(0x18)
        rec = (lo | hi << 32) & 0xffffffffff   # +0x1c = 0x00020080: bit 17 above the address [meas, unk]
        s.mark(rec, 16, 'state', 'TA +0x18 state record')
        r = s.w(rec, 4)
        s.mark(GEN + (r[0] << 3), 16, 'state', 'state record w0 << 3')
        s.ptr(r[2] | (r[3] & 0xff) << 32, 'state record w2|w3.lo')
        d3 = lambda o: s.c('3D', o)[0]
        for o in range(0x88, 0xb0, 8):
            s.ptr(d3(o) | d3(o + 4) << 32, '3D +%#x' % o)
        s.usc_desc(PDS + d3(0x54), '3D +0x54 end-of-render')
        for o, name in ((0x1c8, 'background'), (0x1e0, 'second background (pr_bgnd position)')):
            a, b, dd = d3(o), d3(o + 4), d3(o + 8)
            # which of a/b is code is decided by content: a DOUT word is code, else a USC descriptor [meas]
            for x in (a, b):
                if (s.w(PDS + x) or [0])[0] >> 28 == 0xf:
                    s.pds_prog(PDS + x, PDS + dd, '3D +%#x %s' % (o, name))
                else:
                    s.usc_desc(PDS + x, '3D +%#x %s' % (o, name))
        # geometry context data: 4 records of 0x38 bytes from +0x18
        for i in range(4):
            g = s.c('geom', 0x18 + 0x38 * i, 14)
            for j, h in ((0, 'A'), (6, 'B')):   # two 6-word PDS-state blocks, VDM stream block shape (w1..w5) [meas]
                s.pds_prog(PDS + (g[j + 2] << 4), PDS + g[j + 4], 'geom ctx record %d%s (+%#x)' % (i, h, 0x18 + 0x38 * i + 4 * j),
                           ndata=12)
            s.sp_prog(PDS + g[13], 'geom ctx record %d SP program (word 12 = %#x)' % (i, g[12]))
        lo, hi = s.c('frag', 8, 2)
        s.ptr(lo | hi << 32, 'frag ctx +0x8')
        s.stream()

    def sp_prog(s, a, why):
        ws = s.w(a, 32) or []
        n = 0
        for x in ws:
            n += 4
            if x == 0xd2800000 and n > 16:
                break
        s.mark(a, n, 'PDS code', why + ' (SP words, header + code to halt?)')

    def stream(s):
        st = s.w(STREAM, 36)
        s.mark(STREAM, 4 * 34, 'stream', 'VDM stream (place fixed by rawtri)')
        sz = lambda x: 4 * ((x >> 1) & 0x3f)
        s.pds_prog(PDS + (st[2] << 4), PDS + st[4], 'VDM w0-6 shared', ndata=sz(st[3]))
        stb = GEN + (st[18] << 2)
        s.mark(stb, 0x60, 'state', 'VDM w17-19 state block')
        sb = s.w(stb, 6)
        ind = IND + (sb[5] & 0xfff) * 16   # bit 31 set with a varying (DOUTI) pair [meas HM1]
        e = s.w(ind, 4)
        s.mark(ind, 16, 'state', 'state block +0x14 = %#x -> PDS indirect entry' % sb[5])
        if e[1] or sb[4]:
            s.pds_prog(PDS + (e[1] << 8), PDS + sb[4], 'fragment (state +0x10 data, 0xed entry code)')
        if e[3]:   # word 3: DOUTI block (varying.rs douti_block: nd data words + PDS DOUT.I code through end)
            s.douti_block(e, '0xed entry word 3 (DOUTI block)')
        s.usc_desc(PDS + (e[0] << 4), '0xed entry word 0 (per-pixel)')
        s.pds_prog(PDS + (st[22] & 0xffffff) * 16, PDS + st[24], 'VDM w20-26 vertex', preload=4, ndata=sz(st[23]) - 4)
        s.mark(GEN + (st[28] << 3), 16, 'state', 'VDM w27-28 record (>> 3)')
        s.mark(GEN + (st[30] << 2), 16, 'state', 'VDM w29-30 draw {count, instances}')
        s.mark(GEN + (st[32] << 2), 0x30, 'state', 'VDM w32-33 term block')
        # push constants and literals are DMA sources of the shared program (followed above)

    def tdm(s):
        lo, hi = s.c('TDM', 8, 2)
        s.ptr(lo | hi << 32, 'TDM +0x8')
        lo, hi = s.c('TDM', 0x18, 2)
        a = lo | hi << 32
        if not a:   # no copy job (rawtex: TDM not sent)
            return
        s.mark(a, 0x50, 'stream', 'TDM +0x18 copy stream')
        t = s.w(a, 20)
        s.mark(a & ~0xff, 4, 'state', 'TDM stream page word 0')
        s.data_ptrs(a & ~0xff, 4, 'TDM stream page')
        s.data_ptrs(a, 0x50, 'TDM stream')
        for x in t[13:16]:
            if 0x10000 <= x < 0x100000 and s.idx(PDS + x) is not None:
                y = s.w(PDS + x)[0]
                if y >> 28 == 0xf:
                    s.pds_prog(PDS + x, PDS + t[16], 'TDM stream PDS')
                elif y:
                    s.usc_desc(PDS + x, 'TDM stream USC descriptor')


def nz_ranges(b, gap=0x40):
    r = []
    for o in range(0, len(b), 4):
        if b[o:o + 4] != bytes(4):
            if r and o - r[-1][1] <= gap:
                r[-1][1] = o + 4
            else:
                r.append([o, o + 4])
    return r


def report(B, g, title, allr):
    print('== %s' % title)
    print('%-3s %-14s %-8s %-6s %-7s %s' % ('#', 'va', 'size', 'flags', 'nz B', 'reached: who / what'))
    for k, (va, sz, fl, b) in enumerate(B):
        hs = sorted(g.hits.get(k, []))
        nzb = sum(1 for o in range(0, sz, 4) if b[o:o + 4] != bytes(4)) * 4
        cov = set()
        for s0, e, kind, why in hs:
            cov.update(range(s0 & ~3, min(e, sz), 4))
        un = [(a, e) for a, e in nz_ranges(b) if not any(o in cov for o in range(a, e, 4))]
        kinds = sorted(set(x[2] for x in hs))
        print('%-3d %#-14x %#-8x %#-6x %-7d %s' % (k, va, sz, fl, nzb, ', '.join(kinds) if hs else 'NOT REACHED'))
        if allr:
            for s0, e, kind, why in hs:
                print('      +%#07x..+%#07x %-10s %s' % (s0, e, kind, why))
        if un and hs:
            print('      non-zero, not reached: %s%s' % (' '.join('+%x-%x' % t for t in un[:12]), ' ...(%d)' % len(un) if len(un) > 12 else ''))
    if g.outside:
        print('  outside the prepared buffers (allocated by rawtri itself / not dumped):')
        for a, n, why in sorted(set(g.outside)):
            print('      %#x %s' % (a, why))


def main(a):
    allr = '--all' in a
    a = [x for x in a if x != '--all']
    if len(a) != 2:
        print(__doc__)
        return 2
    cmd, B = open(a[0], 'rb').read(), bufs_of(a[1])
    g = G(B, cmd)
    g.render()
    report(B, g, 'render (TA + 3D), %d buffers' % len(B), allr)
    t = G(B, cmd)
    t.tdm()
    report(B, t, 'readback copy (TDM 137.4 job), not the render', allr)
    both = set(g.hits) | set(t.hits)
    print('buffers reached by neither: %s' % [k for k in range(len(B)) if k not in both])
    print('buffers reached only by the copy: %s' % sorted(set(t.hits) - set(g.hits)))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
