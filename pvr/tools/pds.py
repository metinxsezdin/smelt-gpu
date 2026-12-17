#!/usr/bin/env python3
"""PowerVR D-Series (Volcanic) PDS programs and compute start tables: decoder and builder.

See pvr/PDS-NOTES.md for what is measured and what is inferred.

  pds.py dis WORD...              decode PDS code words (unknown words are printed as unknown)
  pds.py show VA_DUMP [LOG]       decode the compute start chain in a vadump.c dump (+ FW command and
                                  context data from a fulllog.c log, if given)
  pds.py build [--wg N] [--buf VA] [--size N] [--shader VA] [--len N] [--consts VA]
                                  print the words the builder makes
  pds.py check DIR                build from each capture's inputs and compare byte for byte with
                                  DIR/*.va (vadump format: u64 va, u64 size, u64 flags, data)
  pds.py own OUT [--wg N] [--buf VA] [--size N] [--shader VA] [--len N] [--code FILE]
                 [--consts W,W,...] [--tail vendor|ours] [--b2 vendor|end|none] [--stream VA]
                 [--expect FILE] [--expect-base FILE]
                                  write our own structures for one dispatch to OUT in va.bin format, at
                                  addresses the vendor never used (OWN_LAYOUT); for rawcompute --submit-own.
                                  --code puts a 256-byte asm.py program at OWN_USC (shader/len then follow it).
                                  --tail vendor: stream blocks 2-4 point at the vendor programs (va.bin 4, 11,
                                  12, 17); ours (default): their PDS code, data and DMA words are ours too, only
                                  the block-2 USC code 0xe00023aa80 (va.bin 11) stays the vendor's.
                                  --b2 vendor|end|none (with tail ours): block-2 USC = the vendor's 0xe00023aa80
                                  (default), our one-group program 1c030080 at OWN_B2USC, or no block 2 at all.
                                  --expect FILE: 1024 expected words for the vendor sub_3_4 code with these
                                  constants (model: rawcompute.c load_inputs, multiplier k = consts[k-1]);
                                  --expect-base FILE: start from that file (mkraw.py) and redo only the products.
  pds.py owncheck FILE            decode an OUT file again and print it (offline self-check)
  pds.py owndumps DIR             build our placement from each capture's inputs and compare it with the vendor
                                  structures word by word; only the moved-address words may differ

Field layout: Mesa src/imagination/pdsc/pdsc_isa_pack.h (Volcanic, DOUT_EXT) where the captured words
fit it. One difference measured: the 32-bit source field (bits 10-17) holds 2 x the data word index.
"""
import struct
import sys

PDS_HEAP = 0xda00000000
USC_HEAP = 0xe000000000

# ---------------------------------------------------------------- decoder

DST = {0: 'D (DMA to registers)', 1: 'W (write registers)', 2: 'U (start USC task)', 3: 'V', 4: 'I', 5: 'C'}


def dis_word(w, i=None):
    """One PDS code word -> text. Only the forms seen in captures are named."""
    top = w >> 28
    cc = (w >> 27) & 1
    if top == 0xf:  # DOUT, Mesa Volcanic DOUT_EXT layout
        end = (w >> 26) & 1
        src2 = (w >> 18) & 0x7f
        src1 = (w >> 10) & 0xff
        src0 = (w >> 3) & 0x7f
        dst = w & 7
        s0 = 'data[%d:%d]' % (2 * src0, 2 * src0 + 1) if src0 < 64 else \
            ('ptemp64[%d] (hardware value)' % (src0 - 96) if 96 <= src0 < 112 else 'reg64 %#x (unknown)' % src0)
        s1 = 'data[%d]' % (src1 // 2) if not src1 & 1 else 'src1 %#x (odd: unknown)' % src1
        t = 'dout.%s %s, %s' % (DST.get(dst, '%d (unknown)' % dst)[0], s0, s1)
        if src2:
            t += ', src2 %#x (unknown)' % src2
        return t + (' end' if end else '') + (' if-cc' if cc else '') + '    ; ' + DST.get(dst, '?')
    if (w & 0xfffffffc) == 0xdcb40000:
        return 'jump? to instruction %d    ; inferred: conditional, condition unknown (Mesa layout says SP op 9 = idiv: does not fit)' % (w & 3)
    if w == 0xd2800000:
        return 'halt?    ; inferred: last word of programs that do not end with dout ... end (Mesa: SP op 5 = release)'
    if top == 0xd:
        return 'unknown SP word %08x (Mesa: sp op %d, cc %d)' % (w, (w >> 23) & 0xf, cc)
    return 'unknown %08x' % w


def dis(words):
    return ['%2d: %08x  %s' % (i, w, dis_word(w, i)) for i, w in enumerate(words)]


def doutd_src0(lo, hi):
    v = lo | hi << 32
    return 'sbase %#x doffset %d' % (v & 0xffffffffff, (v >> 40) & 0x1fff)


def dout_src1(w):
    return 'last %d store_dest %d cmode %d ao %d bsize %d' % (w >> 31, (w >> 28) & 1, (w >> 26) & 3, (w >> 13) & 0x1fff, w & 0xfff)


def doutu_src0(lo, hi):
    v = lo | hi << 32
    return 'usc %#x (exe %#x) sample_rate %d temps %d' % (USC_HEAP + ((v & 0xffffffff) << 2), v & 0xffffffff, (v >> 33) & 3, ((v >> 35) & 0x3f) * 4)


def explain_data(code, data):
    """Annotate the data words a program reads, using the decoded DOUTs."""
    out = []
    for w in code:
        if w >> 28 != 0xf:
            continue
        src0, src1, dst = (w >> 3) & 0x7f, (w >> 10) & 0xff, w & 7
        if src0 < 64 and 2 * src0 + 1 < len(data):
            lo, hi = data[2 * src0], data[2 * src0 + 1]
            k = {0: doutd_src0(lo, hi), 2: doutu_src0(lo, hi)}.get(dst, 'value %#x' % (lo | hi << 32))
            out.append('  data[%d:%d] = %08x %08x  %s' % (2 * src0, 2 * src0 + 1, lo, hi, k))
        if src1 // 2 < len(data):
            out.append('  data[%d] = %08x  %s' % (src1 // 2, data[src1 // 2], dout_src1(data[src1 // 2])))
    return out


def cdm_block(ws):
    """8-word control stream block. Field names: Mesa csbgen/volcanic/cdm.xml where they fit."""
    k0, k1, k2 = ws[0], ws[1], ws[2]
    t = 'K0 %08x: type %d usc_unified %d pds_temp %d pds_data %d usc_target %d (bits 27-29: %d)' % (
        k0, k0 >> 30, (k0 >> 12) & 0x7f, (k0 >> 7) & 0x1f, (k0 >> 1) & 0x3f, k0 & 1, (k0 >> 27) & 7)
    t += '\n    K1 %08x: PDS data %#x, low bits %#x (Mesa sd_type = bits 2-3)' % (k1, PDS_HEAP + (k1 & ~0xf), k1 & 0xf)
    t += '\n    K2 %08x: PDS code %#x' % (k2, PDS_HEAP + (k2 & ~0xf))
    t += '\n    words 3-7: %s' % ' '.join('%08x' % x for x in ws[3:])
    return t


# ---------------------------------------------------------------- dumps

def load(path):
    d = open(path, 'rb').read()
    i, r = 0, []
    while i < len(d):
        va, sz, fl = struct.unpack_from('<QQQ', d, i)
        i += 24
        r.append((va, fl, d[i:i + sz]))
        i += sz
    return r


def rd(bufs, a, n):
    for va, fl, b in bufs:
        if va <= a and a + 4 * n <= va + len(b):
            return list(struct.unpack_from('<%dI' % n, b, a - va))
    raise KeyError('%#x not in dump' % a)


def log_words(path, tag, n):
    for l in open(path):
        if l.startswith(tag):
            return list(struct.unpack('<%dI' % n, bytes.fromhex(l.split()[4][:8 * n])))
    return None


# ---------------------------------------------------------------- builder

# Addresses the vendor chose (same in all 7 captures). The builder writes at these places.
LAYOUT = dict(stream=0x8000371000, k_code=0xda0001d700, k_data=0xda0001d780, sd_code=0xda0001d680,
              sd_data=0xda0001f000, desc=0x8000020c00)
# Copied, not built: blocks 2-4 of the stream point at vendor programs in va.bin indexes 17 and 12.
STREAM_TAIL = [0x00000004, 0x0001ee8a, 0x0001ef00, 0, 0, 0, 0x02000001, 0,
               0xc8000002, 0x00019a84, 0x00019b00, 0, 0, 0, 0x10000000, 0,
               0xd8000002, 0x00019a86, 0x00019b00, 0, 0, 0, 0x10000000, 0]


def pds_off(va):
    assert va & 0xf == 0 and PDS_HEAP <= va < PDS_HEAP + (1 << 32)
    return va - PDS_HEAP


def build(wg=1, buf=0x800036f000, size=0x1000, shader=0xe000249280, code_len=168, consts=0x8000391000,
          n_consts=8, layout=LAYOUT):
    """Returns {gpu address: [words]} for everything the start of the dispatch needs except the shader,
    the constants themselves and the copied stream blocks 2-4."""
    L = layout
    out = {}
    # Kernel program: 'jump? 2' / dout.U data[0:1] end / dout.W ptemp64[0], data[3] / dout.U data[4:5] if-cc / halt?
    out[L['k_code']] = [0xdcb40002, 0xf4001002, 0xf0001b01, 0xf8003012, 0xd2800000]
    end = (shader + code_len - 4 - USC_HEAP) >> 2          # measured: address of the last code word >> 2
    start = (shader - USC_HEAP) >> 2                        # measured: shader address >> 2
    assert shader & 0xf == 0 and code_len % 4 == 0
    out[L['k_data']] = [end, 0, 0, 0x80000001, start, 0x0000000c]  # 0x80000001, 0xc: copied (see notes)
    # Shared-data program: DMA constants, then the buffer descriptor, into the common store.
    out[L['sd_code']] = [0xf0001000, 0xf4001810]
    assert 0 < n_consts < 0x1000
    out[L['sd_data']] = [consts & 0xffffffff, consts >> 32, 0x1000c000 | n_consts, 0x90000003,
                         L['desc'] & 0xffffffff, L['desc'] >> 32]
    out[L['desc']] = [buf & 0xffffffff, buf >> 32, size]
    # Control stream: block 0 = shared-data program, block 1 = the kernel, blocks 2-4 copied.
    b0 = [0x00000004, pds_off(L['sd_data']) | 2, pds_off(L['sd_code']), 0, 0, 0, 0x02000001, 0]
    b1 = [0x00001085, pds_off(L['k_data']), pds_off(L['k_code']), wg - 1, 0, 0, 0x00001000, 0x01f00000]
    out[L['stream']] = b0 + b1 + STREAM_TAIL
    return out


def inputs_of(bufs):
    """Read the builder inputs back out of a capture (the shader length comes from the end word)."""
    L = LAYOUT
    d = rd(bufs, L['k_data'], 6)
    desc = rd(bufs, L['desc'], 3)
    sd = rd(bufs, L['sd_data'], 6)
    s = rd(bufs, L['stream'], 16)
    shader = USC_HEAP + (d[4] << 2)
    return dict(wg=s[11] + 1, buf=desc[0] | desc[1] << 32, size=desc[2], shader=shader,
                code_len=((d[0] << 2) + USC_HEAP + 4) - shader, consts=sd[0] | sd[1] << 32, n_consts=sd[2] & 0xfff)


def check(d):
    import glob
    import os
    ok = 0
    files = sorted(glob.glob(os.path.join(d, '*.va')))
    for f in files:
        B = load(f)
        inp = inputs_of(B)
        bad = []
        for a, ws in build(**inp).items():
            got = rd(B, a, len(ws))
            if got != ws:
                bad.append('%#x: got %s want %s' % (a, got, ws))
        # the stream must be all zero after the 5 blocks (0xa0 bytes)
        if any(rd(B, LAYOUT['stream'] + 0xa0, 8)):
            bad.append('stream continues past 0xa0')
        print('%-8s %s  inputs: %s' % (os.path.basename(f), 'SAME' if not bad else 'DIFF ' + '; '.join(bad),
              ' '.join('%s=%#x' % kv for kv in inp.items())))
        ok += not bad
    print('%d of %d captures reproduced byte for byte' % (ok, len(files)))
    return ok == len(files)


# ---------------------------------------------------------------- our own placement

# Heaps (6.25 output in the captures; pvr/rawtri.c heap_base): general 0x8000000000 (+0x2000000000, first 0x20000
# reserved), PDS code and data 0xda00000000 (+0x100000000, first 0x10000 reserved), USC code 0xe000000000
# (+0xfe000000, first 0x210000 reserved). Encodings: K1/K2 = PDS heap offset, bits 4-31 (16-byte aligned, < 4 GiB);
# DOUT D sbase 40 bits; DOUT U exe = (USC address - 0xe000000000) >> 2 in 32 bits; FW command +0x18 64 bits.
# Chosen: one page each, past every vendor buffer of the 7 captures (va.bin ends: general 0x80003b1000, PDS
# 0xda0003f000, USC 0xe00024a000; NOREAD buffers end at 0x8000363000 and lie in 0xeb.., 0xfa..), and away from
# rawcompute's own buffers (0x8000023000, 0x8000056000, 0x800036f000 +0x2000, 0x8000371000 +0x20000).
OWN_STREAM = 0x8000400000          # control stream page (flag bit 32 in the record)
OWN_DMA = 0x8000401000             # DMA sources: descriptor +0x000, constants +0x100, block-2 words +0x200
OWN_PDS = 0xda00100000             # PDS page: 8 slots of 0x80 bytes
OWN_USC = 0xe000400000             # kernel USC code (only with --code)
GEN_LO, GEN_HI = 0x8000000000 + 0x20000, 0x8000000000 + 0x2000000000
PDS_LO, PDS_HI = PDS_HEAP + 0x10000, PDS_HEAP + 0x100000000
USC_LO, USC_HI = USC_HEAP + 0x210000, USC_HEAP + 0xfe000000
VENDOR_CONSTS = [0x1023, 0x1045, 0x1067, 0x1089, 0x10ab, 0x10cd, 0x10ef, 0x400]  # measured, 7 of 7 captures
BLOCK2_WORDS = [1, 0, 0, 0, 0, 0, 0, 0x8000]   # DMA'd by block 2 from 0x8000020700 (measured 6 of 6; meaning unknown)
BLOCK2_USC = 0xe00023aa80                     # vendor USC code, va.bin 11 (not ours)
STREAM_FLAG = 1 << 32


def own_layout():
    L = dict(stream=OWN_STREAM, desc=OWN_DMA, consts=OWN_DMA + 0x100, b2words=OWN_DMA + 0x200,
             sd_code=OWN_PDS + 0x000, sd_data=OWN_PDS + 0x080, k_code=OWN_PDS + 0x100, k_data=OWN_PDS + 0x180,
             b2_code=OWN_PDS + 0x200, b2_data=OWN_PDS + 0x280, b34_code=OWN_PDS + 0x300, b34_data=OWN_PDS + 0x380)
    for k, a in L.items():
        if k in ('stream', 'desc', 'consts', 'b2words'):
            assert GEN_LO <= a < GEN_HI and a & 0xff == 0, k
        else:
            assert PDS_LO <= a < PDS_HI and a & 0x7f == 0, k
    return L


OWN_B2USC = OWN_USC + 0x1000       # block-2 USC program with --b2 end
END_GROUP = 0x8000031c              # bytes 1c 03 00 80: last group of every program (pvr/ISA-NOTES.md)


def build_own(wg=1, buf=0x800036f000, size=0x1000, shader=0xe000249280, code_len=168, consts=None, tail='ours',
              stream=OWN_STREAM, b2='vendor'):
    """{address: [words]} for our own placement. Blocks 0-1 through build(); blocks 2-4 as described in main."""
    consts = list(VENDOR_CONSTS if consts is None else consts)
    L = own_layout()
    L['stream'] = stream
    assert USC_HEAP <= shader < USC_HEAP + (1 << 34) and USC_HEAP <= BLOCK2_USC
    out = build(wg=wg, buf=buf, size=size, shader=shader, code_len=code_len, consts=L['consts'],
                n_consts=len(consts), layout=L)
    # build() leaves data words beyond those it names unset: pad each data area to its K0 size (8 words), as the vendor.
    out[L['k_data']] += [0, 0]
    out[L['sd_data']] += [0, 0]
    out[L['consts']] = consts
    s = out[L['stream']]
    if tail == 'ours':
        # block 2: second shared-data program, sd_type USC (K1 low bits 0xa), as the vendor's 0xda0001ef00/ee80
        out[L['b2_code']] = [0xf0001000, 0xf4001812]
        b2usc = BLOCK2_USC if b2 == 'vendor' else OWN_B2USC
        if b2 == 'end':
            out[OWN_B2USC] = [END_GROUP]  # a one-group program: never measured on its own (risk)
        out[L['b2_data']] = [L['b2words'] & 0xffffffff, L['b2words'] >> 32, 0x90000008, 0,
                             (b2usc - USC_HEAP) >> 2, 0, 0, 0]
        out[L['b2words']] = list(BLOCK2_WORDS)
        # blocks 3, 4: type-3 blocks sharing one program and data, as the vendor's 0xda00019b00/9a80
        out[L['b34_code']] = [0xdcb40002, 0xd2800000, 0xf4001003, 0xd2800000]
        out[L['b34_data']] = [1, 0, 0, 0]
        tl = list(STREAM_TAIL)
        tl[1], tl[2] = pds_off(L['b2_data']) | 0xa, pds_off(L['b2_code'])
        tl[9], tl[10] = pds_off(L['b34_data']) | 0x4, pds_off(L['b34_code'])
        tl[17], tl[18] = pds_off(L['b34_data']) | 0x6, pds_off(L['b34_code'])
        out[L['stream']] = s[:16] + tl
        if b2 == 'none':  # stream without block 2: blocks 3, 4 move up (the vendor never did this: risk)
            for k in ('b2_code', 'b2_data', 'b2words'):
                del out[L[k]]
            out[L['stream']] = s[:16] + tl[8:]
        elif b2 not in ('vendor', 'end'):
            raise ValueError('b2 must be vendor, end or none')
    elif tail != 'vendor':
        raise ValueError('tail must be vendor or ours')
    return out, L


def pages(out, code=None):
    """Group the words into page records: [(va, flags, bytes)]."""
    pg = {}
    for a, ws in out.items():
        base = a & ~0xfff
        b = pg.setdefault(base, bytearray(0x1000))
        o = a - base
        assert o + 4 * len(ws) <= 0x1000, hex(a)
        if any(b[o:o + 4 * len(ws)]):
            raise ValueError('overlap at %#x' % a)
        struct.pack_into('<%dI' % len(ws), b, o, *ws)
    if code is not None:
        b = pg.setdefault(OWN_USC, bytearray(0x1000))
        assert not any(b[:len(code)])
        b[:len(code)] = code
    return [(va, 0x333, bytes(b)) for va, b in sorted(pg.items())]


def write_records(path, recs, stream_va):
    with open(path, 'wb') as f:
        for va, fl, b in recs:
            f.write(struct.pack('<QQQ', va, len(b), fl | (STREAM_FLAG if va == stream_va else 0)) + b)


def seed(i):
    i = ((i + 1) * 0x9E3779B1) & 0xffffffff
    i ^= i >> 15
    i = (i * 0x85EBCA77) & 0xffffffff
    return i ^ i >> 13


def vendor_expect(consts, base=None):
    """rawcompute.c load_inputs model of the vendor sub_3_4 code, with multiplier k = consts[k-1] (k = 1..7) and
    4097 for k = 0 (not in the constants: inferred immediate)."""
    M = 0xffffffff
    e = [seed(i) for i in range(1024)] if base is None else list(base)
    mult = [4097] + list(consts[:7])
    for b in range(32):
        if base is None:
            e[256 + b] = (seed(96 + b) - seed(128 + b)) & M
        for k in range(8):
            e[288 + 32 * k + b] = seed(32 * k + b) * mult[k] & M
    return e


def own_check(path):
    """Read an OUT file back and decode its chain (offline self-check)."""
    recs = load(path)
    sva = [va for va, fl, b in recs if fl & STREAM_FLAG]
    assert len(sva) == 1, 'exactly one stream record'
    vas = sorted((va, va + len(b)) for va, fl, b in recs)
    for (a0, a1), (b0, b1) in zip(vas, vas[1:]):
        assert a1 <= b0, 'records overlap'
    s = rd(recs, sva[0], 40)
    print('stream %#x (%d records: %s)' % (sva[0], len(recs), ' '.join('%#x' % va for va, fl, b in recs)))
    for b in range(5):
        ws = s[8 * b:8 * b + 8]
        print('  block %d: %s' % (b, cdm_block(ws)))
        code_va, data_va = PDS_HEAP + (ws[2] & ~0xf), PDS_HEAP + (ws[1] & ~0xf)
        try:
            code, data = program_at(recs, code_va), rd(recs, data_va, 8 if b < 3 else 4)
        except KeyError:
            print('      (vendor program at %#x, not in this file)' % code_va)
            continue
        for l in dis(code):
            print('      ' + l)
        for l in explain_data(code, data):
            print('    ' + l)


VENDOR_OF = dict(stream=0x8000371000, desc=0x8000020c00, consts=0x8000391000, b2words=0x8000020700,
                 sd_code=0xda0001d680, sd_data=0xda0001f000, k_code=0xda0001d700, k_data=0xda0001d780,
                 b2_code=0xda0001ef00, b2_data=0xda0001ee80, b34_code=0xda00019b00, b34_data=0xda00019a80)


def own_vs_dumps(d):
    """For each capture: build our placement from its inputs (tail ours) and compare every structure word by word
    with the vendor's at the vendor address. A difference is accepted only where the word is the address encoding
    of a moved structure (own vs vendor: low/high 32 bits, PDS heap offset with its low flag bits)."""
    import glob
    import os
    ok = 0
    files = sorted(glob.glob(os.path.join(d, '*.va')))
    for f in files:
        B = load(f)
        inp = inputs_of(B)
        consts = rd(B, inp.pop('consts'), inp.pop('n_consts'))
        out, L = build_own(consts=consts, **inp)
        enc = {}
        for k, own in L.items():
            ven = VENDOR_OF[k]
            enc[own & 0xffffffff] = ven & 0xffffffff
            enc[own >> 32] = ven >> 32
            if k not in ('stream', 'desc', 'consts', 'b2words'):
                for lo in (0, 2, 4, 6, 0xa):
                    enc[pds_off(own) | lo] = pds_off(ven) | lo
        words = addr_words = 0
        bad = []
        for k, own in L.items():
            if own not in out:
                continue
            ws = out[own]
            got = rd(B, VENDOR_OF[k], len(ws))
            for i, (x, y) in enumerate(zip(ws, got)):
                words += 1
                if x == y:
                    continue
                if enc.get(x) == y:
                    addr_words += 1
                else:
                    bad.append('%s[%d] ours %08x vendor %08x' % (k, i, x, y))
        print('%-8s %d words, %d differ only as moved addresses, %d other differences %s' % (
            os.path.basename(f), words, addr_words, len(bad), '; '.join(bad)))
        ok += not bad
    print('%d of %d captures: our placement = vendor structures up to the moved addresses' % (ok, len(files)))
    return ok == len(files)


# ---------------------------------------------------------------- show

CTX_NAMES = ['CDM_CONTEXT_PDS0', 'CDM_CONTEXT_PDS1', 'CDM_TERMINATE_PDS', 'CDM_TERMINATE_PDS1',
             'CDM_RESUME_PDS0', 'CDM_CONTEXT_PDS0_B', 'CDM_RESUME_PDS0_B']


def pds1(v):
    return 'data_size %d temp_size %d usc_alloc_size %d usc_alloc_type %d unified_size %d target %d usc_seq_dep %d pds_seq_dep %d' % (
        v & 0x3f, (v >> 6) & 0x1f, (v >> 11) & 0x7ff, (v >> 22) & 1, (v >> 23) & 0x7f, (v >> 30) & 1, (v >> 31) & 1, (v >> 32) & 1)


def program_at(B, code_va, n=16):
    ws = rd(B, code_va, n)
    out = []
    for w in ws:  # programs seen so far end before the first zero word
        if w == 0:
            break
        out.append(w)
    return out


def show(path, log=None):
    B = load(path)
    s = rd(B, LAYOUT['stream'], 40)
    print('control stream %#x' % LAYOUT['stream'])
    for b in range(5):
        ws = s[8 * b:8 * b + 8]
        print('  block %d: %s' % (b, cdm_block(ws)))
        code = program_at(B, PDS_HEAP + (ws[2] & ~0xf))
        data = rd(B, PDS_HEAP + (ws[1] & ~0xf), 8)
        for l in dis(code):
            print('      ' + l)
        for l in explain_data(code, data):
            print('    ' + l)
    if log:
        ctx = log_words(log, 'PTR 129.0 +16', 30)
        fw = log_words(log, 'PTR 129.8 +40', 30)
        print('context data (129.0, first context), RGXFWIF_CDM_REGISTERS_CSWITCH:')
        for i, n in enumerate(CTX_NAMES):
            v = ctx[2 * i] | ctx[2 * i + 1] << 32
            if n.endswith('PDS1'):
                print('  +%#04x %-20s %#x  %s' % (8 * i, n, v, pds1(v)))
            else:
                print('  +%#04x %-20s %#x  code %#x data %#x' % (8 * i, n, v, PDS_HEAP + (v & 0xfffffff0), PDS_HEAP + ((v >> 32) & 0xfffffff0)))
                for l in dis(program_at(B, PDS_HEAP + (v & 0xfffffff0))):
                    print('        ' + l)
        print('  rest (+0x38..+0x77): %s' % ('all zero' if not any(ctx[14:]) else ctx[14:]))
        print('FW command (129.8, 0x78 bytes, RGXFWIF_CMD_COMPUTE; sCDMRegs at +8 per the alignment table):')
        print('  ' + ' '.join('%08x' % x for x in fw))


def main(a):
    if not a:
        print(__doc__)
        return 1
    if a[0] == 'dis':
        for l in dis([int(x, 16) for x in a[1:]]):
            print(l)
    elif a[0] == 'show':
        show(a[1], a[2] if len(a) > 2 else None)
    elif a[0] == 'check':
        return 0 if check(a[1]) else 1
    elif a[0] == 'own':
        names = {'--wg': 'wg', '--buf': 'buf', '--size': 'size', '--shader': 'shader', '--len': 'code_len',
                 '--stream': 'stream'}
        kw, code, exp, base = {}, None, None, None
        for k, v in zip(a[2::2], a[3::2]):
            if k == '--code':
                code = open(v, 'rb').read()
                assert len(code) == 256, 'CODE must be 256 bytes (asm.py output)'
                n = max(i + 1 for i in range(64) if struct.unpack_from('<I', code, 4 * i)[0])
                assert struct.unpack_from('<I', code, 4 * n - 4)[0] >> 31, 'CODE does not end with a group end'
                kw['shader'], kw['code_len'] = OWN_USC, 4 * n
            elif k == '--consts':
                kw['consts'] = [int(x, 0) for x in v.split(',')]
            elif k == '--tail':
                kw['tail'] = v
            elif k == '--b2':
                kw['b2'] = v
            elif k == '--expect':
                exp = v
            elif k == '--expect-base':
                base = [int(x, 16) for x in open(v).read().split()]
                assert len(base) == 1024
            else:
                kw[names[k]] = int(v, 0)
        out, L = build_own(**kw)
        recs = pages(out, code)
        write_records(a[1], recs, L['stream'])
        for va, fl, b in recs:
            print('%#x size 0x1000%s' % (va, '  (control stream)' if va == L['stream'] else ''))
        for addr, ws in sorted(out.items()):
            print('  %#x: %s' % (addr, ' '.join('%08x' % w for w in ws)))
        if exp:
            if code is not None and base is None:
                raise SystemExit('with --code give --expect-base (mkraw.py expect file) as well')
            open(exp, 'w').write('\n'.join('%08x' % x for x in vendor_expect(kw.get('consts', VENDOR_CONSTS), base)))
    elif a[0] == 'owncheck':
        own_check(a[1])
    elif a[0] == 'owndumps':
        return 0 if own_vs_dumps(a[1]) else 1
    elif a[0] == 'build':
        kw = {}
        names = {'--wg': 'wg', '--buf': 'buf', '--size': 'size', '--shader': 'shader', '--len': 'code_len', '--consts': 'consts'}
        for k, v in zip(a[1::2], a[2::2]):
            kw[names[k]] = int(v, 0)
        for addr, ws in sorted(build(**kw).items()):
            print('%#x: %s' % (addr, ' '.join('%08x' % w for w in ws)))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
