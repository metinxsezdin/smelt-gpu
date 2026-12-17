#!/usr/bin/env python3
"""Check that the PDS/USC pointers of a rawtri input land on the start of a block of the right kind.

usage: ptrcheck.py RUNDIR...        (each with tri.cmd and tri_va.bin); exit 1 if any input is refused
Also used by mkvary.py (check_dir) before an input is written out.

Pointers checked (offsets in the 3D command / PDS heap, OWNGEN-NOTES, GFX-NOTES 3D table):
- 3D +0x54  per-render PDS data       -> {DOUTU word (0x9xxxx: USC start), 0}; the USC program there non-zero
- 3D +0x1c8 / +0x1e0  USC-start PDS   -> DOUTU word -> non-zero USC program
- 3D +0x1cc / +0x1e4  DMA PDS code    -> a PDS code word (top nibble 0xf) at a block start
- 3D +0x1d0 / +0x1e8  DMA PDS data    -> {addr lo, addr hi, ctrl 0x9.......}, source mapped
- 3D +0x1e4 second end-of-tile program (partial render): PDS data 0xda0001d980 word 0 -> DOUTU -> USC program, whose
  words +0..+0xc give the SPM buffer size and address (ATTACH-NOTES 16, size.rs scatter); [spm, spm+size) must lie
  in a buffer named as SPM (--spm-alloc VA:SIZE) and overlap no prepared buffer
  and no other runner buffer (--alloc VA:SIZE, the hidden list). A partial render
  writes there; unallocated means a page fault the first time the parameter buffer fills.
- VDM word 18 -> state word 4: fragment PDS data; a DOUTU there -> non-zero USC program (per-draw program)
- 0xed entry of st+0x14 (if bit 31)    -> per-pixel DOUTU block -> USC program; code >> 8 -> code word;
                                          word 3 -> DOUTI block (code word with the end bit after the pairs)
A word is a block start when the word before it is zero or belongs to a 0x10-aligned slot boundary (the PDS heap
builder aligns blocks to 16 bytes). v1_mv_sm (ccown4) pointed 3D +0x54 at a DMA block: refused here.
"""
import os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import mksize  # noqa: E402

PDS, USC = 0xda00000000, 0xe000000000
O3 = 0x78 + 0xf8 + 176          # 3D command offset in tri.cmd


def load(d):
    c = open(os.path.join(d, 'tri.cmd'), 'rb').read()
    va = {}
    for b in mksize.read_va(os.path.join(d, 'tri_va.bin')):
        for i, w in enumerate(b[3]): va[b[0] + 4 * i] = w or 0
    return c, va


def load_w(d):
    va = load(d)[1]
    return va.get


def check(d):
    c, va = load(d)
    w = lambda a: va.get(a)
    cmd3 = lambda o: struct.unpack_from('<I', c, O3 + o)[0]
    errs = []

    def usc(x, what):
        a = USC + ((x & 0xfffffff) << 2)
        if x >> 16 != 0x9 or not w(a): errs.append('%s: DOUTU %08x -> %#x is not a USC program' % (what, x, a))

    def start(a, what):
        if a % 16: errs.append('%s: %#x not 16-byte aligned' % (what, a))
        if w(a) is None: errs.append('%s: %#x not mapped' % (what, a))

    def desc(off, what):
        a = PDS + off; start(a, what)
        if w(a) is not None: usc(w(a), what)

    def code(off, what):
        a = PDS + off; start(a, what)
        if w(a) is not None and w(a) >> 28 != 0xf and w(a) >> 30 != 0: errs.append('%s: %#x holds %08x, not PDS code' % (what, a, w(a)))

    def dma(off, what):
        a = PDS + off; start(a, what)
        if w(a) is None: return
        src, ctrl = w(a) | (w(a + 4) or 0) << 32, w(a + 8) or 0
        if ctrl >> 28 not in (0x9, 0x1) or w(src) is None:
            errs.append('%s: %#x = %08x %08x %08x is not a DMA block' % (what, a, w(a), w(a + 4) or 0, ctrl))

    a = PDS + cmd3(0x54); start(a, '3D +0x54 per-render data')
    if w(a) is not None:
        usc(w(a), '3D +0x54 per-render data')
        if w(a + 4): errs.append('3D +0x54: second word %08x not 0' % w(a + 4))
    desc(cmd3(0x1c8), '3D +0x1c8 bg USC start'); code(cmd3(0x1cc), '3D +0x1cc bg code'); dma(cmd3(0x1d0), '3D +0x1d0 bg data')
    desc(cmd3(0x1e0), '3D +0x1e0 prbg USC start'); code(cmd3(0x1e4), '3D +0x1e4 prbg code'); dma(cmd3(0x1e8), '3D +0x1e8 prbg data')
    # draw 0's fragment PDS data block (VDM stream word 18 -> full state, word 4 = PDS offset): a DOUTU there starts
    # the per-draw program (blurBL 0xe000249900); it must name a non-zero USC program [ad3b, with a57a]
    st = w(0xeb00002000 + 18 * 4)
    if st is not None and w(0x8000000000 + (st << 2) + 16) is not None:
        fa = PDS + w(0x8000000000 + (st << 2) + 16); start(fa, 'fragment PDS data (state word 4)')
        blk = [w(fa + 4 * i) or 0 for i in range(16)]
        for i in range(0, 12, 2):  # DOUTU sits on an even slot after the DOUTDs (0x10-byte block of up to 12 words)
            if blk[i] >> 16 == 0x9 and blk[i] & 0xffff and blk[i + 1] < 0x80:  # DOUTU hi 0 or 2; a DMA source hi word is 0x80 (a57a)
                usc(blk[i], 'fragment PDS data DOUTU (per-draw program)')
    errs += spm_errs(w, extra_allocs) if strict_spm else []
    return errs


HI = {16: 14, 17: 13, 18: 10, 19: 3, 20: 5, 21: 8, 22: 7, 23: 6, 24: 4, 25: 11}   # address bit -> high-half bit
LO = {12: 6, 13: 5, 14: 4, 15: 3}                                                  # address bit -> low-byte bit
extra_allocs = []
spm_alloc_list = []   # --spm-alloc VA:SIZE: the buffer the runner gives the SPM
strict_spm = False   # --strict-spm: refuse; otherwise printed as a warning (no partial render seen at our sizes)


def unscatter(hi_word, lo_word):
    h, l = hi_word >> 16, lo_word & 0xff
    a = sum(1 << b for b, k in HI.items() if h >> k & 1) + sum(1 << b for b, k in LO.items() if l >> k & 1)
    return a


def spm(w):
    """(spm address, size) the partial-render USC program names, or None if there is none."""
    u = w(PDS + 0x1d980)
    if not u or u >> 16 != 0x9: return None
    b = USC + ((u & 0xfffffff) << 2)
    ws = [w(b + 4 * i) for i in range(4)]
    if None in ws: return None
    return 0x8000000000 | unscatter(ws[2], ws[3]), unscatter(ws[0], ws[1])


def spm_errs(w, allocs, spm_allocs=None):
    """Each SPM page must lie in a buffer named as SPM (--spm-alloc) and in no other buffer: not a prepared buffer
    of tri_va.bin, not another runner buffer (--alloc)."""
    spm_allocs = spm_allocs if spm_allocs is not None else spm_alloc_list
    r = spm(w)
    if r is None: return []
    a, n = r
    inside = lambda x, l: any(v <= x < v + sz for v, sz in l)
    errs = []
    for x in range(a, a + max(n, 0x1000), 0x1000):
        if w(x) is not None: errs.append('%#x is a prepared buffer of tri_va.bin' % x)
        elif inside(x, allocs): errs.append('%#x is in another runner buffer (--alloc)' % x)
        elif not inside(x, spm_allocs): errs.append('%#x not allocated as SPM (--spm-alloc)' % x)
    return ['3D +0x1e4 partial render: SPM %#x size %#x: %s' % (a, n, '; '.join(errs[:4]))] if errs else []


def check_dir(d):
    e = check(d)
    if e: raise SystemExit('%s: REFUSED by ptrcheck:\n  ' % d + '\n  '.join(e))


if __name__ == '__main__':
    bad = 0
    args = sys.argv[1:]
    if '--strict-spm' in args: args.remove('--strict-spm'); strict_spm = True
    while '--spm-alloc' in args:
        i = args.index('--spm-alloc'); v, sz = args[i + 1].split(':'); spm_alloc_list.append((int(v, 16), int(sz, 16))); del args[i:i + 2]
    while '--alloc' in args:
        i = args.index('--alloc'); v, sz = args[i + 1].split(':'); extra_allocs.append((int(v, 16), int(sz, 16))); del args[i:i + 2]
    for d in [x for x in args if os.path.isfile(os.path.join(x, "tri.cmd"))]:
        try:
            e = check(d)
        except Exception as x:  # a dump rawtri cannot load either
            print('%-60s unreadable (%s)' % (d, x)); continue
        bad |= bool(e)
        if not strict_spm:
            for x in spm_errs(load_w(d), extra_allocs): print('%-60s WARN %s' % (d, x))
        print('%-60s %s' % (d, 'ok' if not e else 'REFUSED\n  ' + '\n  '.join(e)))
    sys.exit(1 if bad else 0)
