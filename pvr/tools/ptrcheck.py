#!/usr/bin/env python3
"""Check that the PDS/USC pointers of a rawtri input land on the start of a block of the right kind.

usage: ptrcheck.py RUNDIR...        (each with tri.cmd and tri_va.bin); exit 1 if any input is refused
Also used by mkvary.py (check_dir) before an input is written out.

Pointers checked (offsets in the 3D command / PDS heap, OWNGEN-NOTES, GFX-NOTES 3D table):
- 3D +0x54  per-render PDS data       -> {DOUTU word (0x9xxxx: USC start), 0}; the USC program there non-zero
- 3D +0x1c8 / +0x1e0  USC-start PDS   -> DOUTU word -> non-zero USC program
- 3D +0x1cc / +0x1e4  DMA PDS code    -> a PDS code word (top nibble 0xf) at a block start
- 3D +0x1d0 / +0x1e8  DMA PDS data    -> {addr lo, addr hi, ctrl 0x9.......}, source mapped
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
    return errs


def check_dir(d):
    e = check(d)
    if e: raise SystemExit('%s: REFUSED by ptrcheck:\n  ' % d + '\n  '.join(e))


if __name__ == '__main__':
    bad = 0
    for d in [x for x in sys.argv[1:] if os.path.isfile(os.path.join(x, "tri.cmd"))]:
        try:
            e = check(d)
        except Exception as x:  # a dump rawtri cannot load either
            print('%-60s unreadable (%s)' % (d, x)); continue
        bad |= bool(e)
        print('%-60s %s' % (d, 'ok' if not e else 'REFUSED\n  ' + '\n  '.join(e)))
    sys.exit(1 if bad else 0)
