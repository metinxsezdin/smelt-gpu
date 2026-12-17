#!/usr/bin/env python3
"""Texture image state, scissor and draw-stream words of the captri render, built from named fields and checked byte
for byte against the batch-4 captures (pvr/TEXTURE-NOTES.md, sections 6-9). Vendor bytes are read from the captures
at run time; nothing vendor-made is stored here except the constant words marked [copied].

  texstate.py check CAPDIR         rebuild every object for every batch-4 capture (b34-b38, t*, bl*, sc*, md*, c00;
                                   not the v* runs) and compare; prints fit and held-out right/total separately
  texstate.py image W H [--fmt rgba8|bgra8|r8] [--va VA]      print the image-state words
  texstate.py scissor X Y W H                                  print the two VDM scissor words
  texstate.py stream                                           print a 1-draw and a 2-draw stream for the c00 layout
  texstate.py check6 CAPDIR        batch 6 (cap6/out): sampled image states (0xf0000xxxxx entries) and sampler words
                                   (0xf04000ffxx) rebuilt from the app config; fit and held-out (HELD6) apart
  texstate.py simage W H [--fmt F] [--swz rgba] [--linear PITCH] [--va VA]   sampled image state (8 words)
  texstate.py sampler [--mag 0|1] [--min 0|1] [--mip 0|1] [--u M] [--v M] [--bias F] [--maxlod F] [--aniso N]
                      [--unnorm] [--border VK]                 sampler words (4); M = Vulkan address mode 0-3

CAPDIR = scratchpad cap4/out (NAME.out + NAME.va.ta3d). Fields come from the app config (CONFIG/CONFIG4 lines of
NAME.out) and from *operands* (addresses the vendor chose, PDS code/data words); never from the words being checked.

Batch 6 (TEXTURE-NOTES 12) adds the state the texture unit reads: image entries at 0xf000000000 + 16 x image index and
sampler entries at 0xf000000000 + 16 x sampler index (indices = the descriptor pair, an operand).
Older text, batch 4 only: what is NOT here, because no capture shows it: the sampler words (filter, address modes, border) and the image state
the texture unit reads when sampling. The image state built here is the one the vendor writes for the texture as the
destination of the upload (TQ) job; its fields are the texture's (size, format, VA, stride). See TEXTURE-NOTES 6.
"""
import os, re, struct, sys

GEN = 0x8000000000
STREAM = 0xeb00002000
IMG_UPLOAD = 0xf040011000          # where the upload job's destination state sits in every uploaded run [meas]

# fit sets: rules were read off these; everything else in CAPDIR (minus v*) is held out
FIT = {'image': {'t00_base', 't01_w8', 't05_r8', 't13_64', 'b34_tex_k'},
       'scissor': {'sc00_static', 'sc02_top'},
       'stream': {'c00_base', 'md00_two', 'md02_i16', 'md03_i32'}}


# ------------------------------------------------------------------ builders
def image_state(w, h, va, fmt='rgba8', pitch=None):
    """Image state of a 2D texture (form written for the upload destination). 10 words (+0..+0x24).
    [meas] size fields (W-1 at bits 27-40, H-1 at 42-55: same as TARGET 6.2), VA at +8/+0xc bits 0-7, stride
    (pitch/4-1) << 14 at +0xc, +0x10 = 0x100. [fit] format: rgba8 and bgra8 0x000c0000, r8 0 (bits 18-19).
    [fit, odd] layout bits 0-2: 1 for 1x1, 4 (linear, TARGET 6.3) for every other size, optimal tiling included.
    [copied] low bits 0xb60, 0x40000000 at +0xc, +0x20/+0x24 = 0xfff / 0x24000 (the next 16-byte entry)."""
    pitch = pitch or 4 * w
    layout = 1 if (w, h) == (1, 1) else 4
    f = {'rgba8': 0xc0000, 'bgra8': 0xc0000, 'r8': 0}[fmt]
    w0 = ((w - 1) & 0x1f) << 27 | f | 0xb60 | layout
    w1 = (w - 1) >> 5 | (h - 1) << 10
    w3 = 0x40000000 | ((pitch // 4 - 1) << 14 if w * h > 1 else 0) | (va >> 32) & 0xff
    return [w0, w1, va & 0xffffffff, w3, 0x100, 0, 0, 0, 0xfff, 0x24000]


def state_index(addr):
    """0x04000000 | (addr - 0xf040000000) / 16  [inf TARGET 6.3; used for 0x04001100 / 0x04003100 here]."""
    return 0x04000000 | (addr - 0xf040000000) >> 4


def scissor(x, y, w, h):
    """VDM stream words +0x20 / +0x24 (first 0x09000000 block): x0 | x1 << 16, y0 | y1 << 16, x1/y1 exclusive.
    [fit sc00/sc02, held-out sc03 and every full-target run]."""
    return [x | (x + w) << 16, y | (y + h) << 16]


# PPP state header item widths in words (Mesa STATE_HEADER order; region clip 2, viewport 6, bit 23 (stream-out program) 2 [Mesa TA_STATE_STREAM_OUT1/2 guess], rest 1) [fit 3 headers]
WIDTH = {0: 1, 1: 1, 2: 1, 7: 1, 8: 1, 10: 2, 11: 6, 16: 1, 17: 1, 18: 1, 19: 1, 20: 1, 21: 1, 22: 1, 23: 2}


def state_bytes(header):
    """Bytes of a PPP state block = 4 x (1 + sum of item widths) [fit 0x00ff0d87 -> 0x5c, 0x80 -> 8, 0x183 -> 0x14]."""
    n = 1
    for b in range(32):
        if header >> b & 1:
            if b not in WIDTH: raise ValueError('header bit %d not known' % b)
            n += WIDTH[b]
    return 4 * n


def pad16(n): return (n + 15) // 16 * 16


def draw_objects(d):
    """One draw's state-dependent objects. d: st (state VA), header, count, first, index (None or dict va, bits).
    Returns (stream words after the vertex block, {addr: words}, st word, term address)."""
    sb = state_bytes(d['header'])
    rec = d['st'] + pad16(sb)
    objs = {}
    nrec = 1
    if d['index']:
        ix = d['index']; size = ix['bits'] // 8
        # [fit md02/md03] {VA lo, VA hi, (first+count) x size bytes, 1 if 32-bit}; firstIndex itself goes in the record
        objs[rec] = [ix['va'] & 0xffffffff, ix['va'] >> 32, (d['first'] + d['count']) * size, int(ix['bits'] == 32)]
        objs[rec + 0x10] = [d['count'], 1, d['first'], 0]
        nrec = 2
        tail = rec + 0x30
    else:
        objs[rec] = [d['count'], 1, d['first'], 0]
        tail = rec + 0x10
    blk = [0x06000000, (tail - GEN) >> 3, nrec << 23 | 0x10, (rec - GEN) >> 2, 0x00fc0020]
    return blk, objs, 0x01000020 | sb << 12, tail + 0x10


def stream(draws, sc, size):
    """VDM control stream for N draws [fit c00/md00/md02/md03]. Each draw: sh (code word, size word, data offset),
    vs (code word, size word, data offset) = PDS operands; st, header, count, first, index."""
    s = []; objs = {}; term = None
    for i, d in enumerate(draws):
        blk, o, stw, term = draw_objects(d); objs.update(o)
        sh = [0x08000000, 0x04800000, d['sh'][0], d['sh'][1], d['sh'][2], 0]
        if i == 0:
            s += sh + [0]
            s += [0x09000000] + scissor(*sc) + [1]
            s += [0x09000000, size[0] << 16, size[1] << 16, 1]
            s += [0x08000000, 3, 0x0a000000, (d['st'] - GEN) >> 2, stw]
        else:
            s += sh + [(d['st'] - GEN) >> 2, stw]
        s += [0x08200000, 0x04027e00, d['vs'][0], d['vs'][1], d['vs'][2], 0, 0x00200080]
        s += blk
    s += [(term - GEN) >> 2, 0x0100c020, 0, 0]
    return s, objs


# ------------------------------------------------------------------ captures
def load(p):
    d = open(p, 'rb').read(); o = 0; B = {}
    while o < len(d):
        va, ln, fl = struct.unpack('<QQQ', d[o:o + 24]); o += 24; B[va] = d[o:o + ln]; o += ln
    return B


def rd(B, a, n):
    for va, x in B.items():
        if va <= a and a + 4 * n <= va + len(x): return list(struct.unpack_from('<%dI' % n, x, a - va))
    return None


def config(p):
    c = {}
    for l in open(p):
        if l.startswith('CONFIG'):
            for kv in l.split()[1:]:
                k, _, v = kv.partition('='); c[k] = v
    return c


def operands(B, cfg):
    """Per-draw operands read from the stream at fixed template positions: PDS words and the state address. Only
    these are taken from the capture; every other stream word is built and compared."""
    s = rd(B, STREAM, 256); draws = []
    ndraw = int(cfg.get('draws', 1)); idx = int(cfg.get('index', 0)); vb = cfg.get('vb') == '1'
    i = 0
    for k in range(ndraw):
        d = {'sh': s[i + 2:i + 5]}
        if k == 0:
            st = s[i + 18]; i += 20
        else:
            st = s[i + 6]; i += 8
        d['st'] = GEN + (st << 2)
        d['vs'] = s[i + 2:i + 5]; i += 7 + 5
        d['header'] = rd(B, d['st'], 1)[0]
        d['count'] = 3 * int(cfg.get('tris', 1))
        d['first'] = 3 * k if (vb or idx) and k else 0      # captri: second draw starts at vertex/index 3
        if idx:
            rec = d['st'] + pad16(state_bytes(d['header']))
            w = rd(B, rec, 2)
            d['index'] = {'va': w[0] | w[1] << 32, 'bits': idx}   # VA = operand (vendor allocation)
        else:
            d['index'] = None
        draws.append(d)
    return draws


def check(cap):
    names = sorted(n[:-4] for n in os.listdir(cap) if n.endswith('.out') and not n.startswith('v')
                   and os.path.exists(os.path.join(cap, n[:-4] + '.va.ta3d')))
    tot = {}
    def score(kind, name, ok, words, note=''):
        part = 'fit' if name in FIT[kind] else 'held-out'
        t = tot.setdefault((kind, part), [0, 0, 0, 0]); t[0] += ok; t[1] += 1
        t[2] += words[0]; t[3] += words[1]
        if not ok: print('  FAIL %-8s %-12s %s' % (kind, name, note))
    for n in names:
        cfg = config(os.path.join(cap, n + '.out')); B = load(os.path.join(cap, n + '.va.ta3d'))
        # image state (only where the upload job left it; t07 host-written has none in the dump)
        if cfg.get('tex') == '1':
            got = rd(B, IMG_UPLOAD, 10)
            if got and (got[0] & 0xb60) == 0xb60:
                fmt = {'0': 'rgba8', '1': 'bgra8', '2': 'r8'}[cfg.get('texfmt', '0')]
                va = got[2] | (got[3] & 0xff) << 32                           # operand: vendor's allocation
                want = image_state(int(cfg['texw']), int(cfg['texh']), va, fmt)
                same = sum(a == b for a, b in zip(got, want))
                score('image', n, got == want, (same, len(want)),
                      'got %s want %s' % (' '.join('%08x' % x for x in got), ' '.join('%08x' % x for x in want)))
            else:
                print('  (no upload image state in %s: %s)' % (n, 'host-written texture' if cfg.get('texhost') == '1'
                                                                else 'absent'))
        # scissor
        sc = [int(x) for x in cfg.get('scissor', '0,0,32,32').split(',')]
        got = rd(B, STREAM + 0x20, 2); want = scissor(*sc)
        score('scissor', n, got == want, (sum(a == b for a, b in zip(got, want)), 2),
              'got %s want %s' % (got, want))
        # stream + draw records + index blocks
        if cfg.get('clear') == '1': continue
        try:
            dr = operands(B, cfg)
            size = int(cfg.get('size', 32))
            s, objs = stream(dr, sc, (size, size))
        except Exception as e:  # noqa
            score('stream', n, False, (0, 1), 'operands: %s' % e); continue
        gots = rd(B, STREAM, len(s) + 4)
        ok = gots[:len(s)] == s and gots[len(s):] == [0] * 4
        nop = 6 * len(dr) + sum(2 for d in dr if d['index'])          # operand words taken, not counted
        good = sum(a == b for a, b in zip(gots, s)); total = len(s)
        bad = [k for k in range(len(s)) if gots[k] != s[k]]
        for a, ws in objs.items():
            g = rd(B, a, len(ws)); good += sum(x == y for x, y in zip(g, ws)); total += len(ws)
            if g != ws: ok = False; bad.append('obj %#x got %s want %s' % (a, g, ws))
        score('stream', n, ok, (good - nop, total - nop), 'mismatch at %s' % bad[:6])
    print()
    for kind in ('image', 'scissor', 'stream'):
        for part in ('fit', 'held-out'):
            t = tot.get((kind, part))
            if t: print('%-8s %-9s captures %3d/%-3d words %4d/%d' % (kind, part, t[0], t[1], t[2], t[3]))
    return 0 if all(t[0] == t[1] for t in tot.values()) else 1


# ------------------------------------------------------------------ batch 6: sampled image state and sampler
TEXSTATE = 0xf000000000
HELD6 = {'s06_clUV', 's09_bob', 's11_biasn', 's16_offn', 'z06_100x7', 'p04_r8w3', 'w03_1rgb', 'x03_size',
         'b08_pmmask', 'b09_pmtex', 'a07_tr2', 'i05_bgra', 'r02_astc8'}
# format -> (code at bits 16+, channel map R,G,B,A (0-3 = memory channel, 4 = one, 5 = zero), word +0x10, word +0x1c)
# [fit: rgba8 k00, bgra8 f01, r8 f02, rgba16f f04, astc r01, r32f i04 (attachment read); held-out r02 astc]
SFMT = {'rgba8': (0x06, (0, 1, 2, 3), 0, 0), 'bgra8': (0x06, (2, 1, 0, 3), 0x100, 0),
        'r8': (0x00, (0, 5, 5, 4), 0x100, 0), 'rg8': (0x03, (0, 1, 5, 4), 0x200, 0, 0x8000), 'rgba16f': (0x0e, (0, 1, 2, 3), 0, 0),
        'astc': (0x31, (0, 1, 2, 3), 0, 0x10000), 'r32f': (0x09, (0, 5, 5, 4), 0x100, 0)}
# batch 25 (cap25lin, linear only): format codes and +0x10/+0x1c words TO BE MEASURED (code None = image entry not built);
# channel maps are guesses (two-channel R,G,0,1 as r8's R,0,0,1; a8 0,0,0,A).
SFMT.update({'r16f': (None, (0, 5, 5, 4), None, None), 'rg16f': (None, (0, 1, 5, 4), None, None),
             'a8': (None, (5, 5, 5, 0), None, None),
             'rg32f': (None, (0, 1, 5, 4), None, None)})
BPP = {'rgba8': 4, 'bgra8': 4, 'r8': 1, 'rgba16f': 8, 'r32f': 4, 'r16f': 2, 'rg16f': 4, 'a8': 1, 'rg8': 2, 'rg32f': 8}
TFMT6 = {'0': 'rgba8', '1': 'bgra8', '2': 'r8', '3': 'rgba16f', '4': 'astc', '5': 'r8',
         '6': 'r16f', '7': 'rg16f', '8': 'a8', '9': 'rg8', '10': 'rg32f'}


def tfmt(cfg, out):
    """Texture format name of a run; texfmt=8 (a8khr) that fell back prints 'A8KHR fallback' and is R8 + swizzle."""
    f = TFMT6[cfg.get('texfmt', '0')]
    if f == 'a8' and 'A8KHR fallback' in open(out).read(): f = 'r8'
    return f


def swizzle(fmt, swz='rgba'):
    """4 x 3 bits at bits 3-14: R select at 12-14, G 9-11, B 6-8, A 3-5; codes 0-3 = channel, 4 = one, 5 = zero.
    The view swizzle is composed with the format's channel map (BGRA8 = RGBA8 code + swapped selects) [fit k00 f01 f02
    f03 w01 w02 w04; held-out w03]."""
    base = SFMT[fmt][1]; v = 0
    for i, c in enumerate(swz):
        sel = 5 if c == '0' else 4 if c == '1' else base['rgba'.index(c)]
        v |= sel << (3 * (3 - i))
    return v


def sampled_image(w, h, va, fmt='rgba8', swz='rgba', pitch=None):
    """Image entry the texture unit reads (8 words, +0..+0x1c) [meas k00/t00L; fit batch 6, see TEXTURE-NOTES 12.2].
    +0: (W-1)&31 << 27 | format << 16 | swizzle << 3 | layout (1 twiddled = optimal, 4 linear); +4: (W-1) >> 5 |
    (H-1) << 10; +8/+0xc: VA bits 0-39 | 0x40000000 [copied] | linear: (rowPitch/bpp - 1) << 14 (row length in texels).
    Optimal uncompressed images of at least 8x8 use another +8/+0xc form, not decoded: those two words come back as
    None (not built), +0x1c = 0x20000 [copied]."""
    code, _, w4, w7 = SFMT[fmt][:4]
    if code is None: return [None] * 8                       # format code not measured yet
    layout = 4 if pitch else 1
    w0 = ((w - 1) & 31) << 27 | code << 16 | (SFMT[fmt][4:] or (0,))[0] | swizzle(fmt, swz) << 3 | layout  # RG8: bit 15 too [capst]
    w1 = (w - 1) >> 5 | (h - 1) << 10
    other = not pitch and fmt != 'astc' and w >= 8 and h >= 8
    if other: return [w0, w1, None, None, w4, 0, 0, 0x20000]
    stride = (pitch // BPP[fmt] - 1) << 14 if pitch else 0
    return [w0, w1, va & 0xffffffff, 0x40000000 | stride | (va >> 32) & 0xff, w4, 0, 0, w7]


ADDR = {0: 0, 1: 1, 2: 2, 3: 4}   # Vulkan address mode -> 3-bit code (repeat, mirror, clamp edge, clamp border)


def sampler(mag=0, mn=0, mip=0, u=0, v=0, w=None, bias=0.0, maxlod=0.0, aniso=1, unnorm=0, border=4):
    """Sampler entry (4 words) [fit batch 6 S group, held-out s06 s09 s11 s16; TEXTURE-NOTES 12.3].
    +0 = 0xfff + bias x 256; +4 = maxLod x 2 (bits 0-4) | log2(aniso) << 5 | mag << 8 | min << 10 | mip << 12 |
    U << 13 | V << 16 | W << 19 (3-bit codes) | unnorm << 24; +8 = border (float colours: VK value / 2); +0xc = 0.
    Fields seen at one value only (maxLod, aniso, unnorm) are [fit, 1 point]."""
    w = u if w is None else w
    a = (aniso.bit_length() - 1) << 5 if aniso > 1 else 0
    w1 = (int(round(maxlod * 2)) | a | mag << 8 | mn << 10 | mip << 12 | ADDR[u] << 13 | ADDR[v] << 16 | ADDR[w] << 19
          | unnorm << 24)
    return [(0xfff + int(round(bias * 256))) & 0xffffffff, w1, border >> 1, 0]


def texlayout(p):
    for l in open(p):
        m = re.match(r'TEXLAYOUT .* rowPitch (0x[0-9a-f]+)', l)
        if m: return int(m.group(1), 16)
    return None


def check6(cap):
    names = [n[:-4] for n in sorted(os.listdir(cap)) if n.endswith('.out')
             and os.path.exists(os.path.join(cap, n[:-4] + '.va.ta3d'))]
    tot = {}; fails = 0

    def cmp(kind, n, got, want):
        nonlocal fails
        part = 'held-out' if n in HELD6 else 'fit'
        idx = [i for i, x in enumerate(want) if x is not None]
        ok = all(got[i] == want[i] for i in idx)
        t = tot.setdefault((kind, part), [0, 0, 0, 0, 0])
        t[0] += ok; t[1] += 1; t[2] += sum(got[i] == want[i] for i in idx); t[3] += len(idx); t[4] += len(want) - len(idx)
        if not ok:
            fails += 1
            print('  FAIL %-7s %-12s got %s want %s' % (kind, n, ' '.join('%08x' % x for x in got),
                                                         ' '.join('--------' if x is None else '%08x' % x for x in want)))
    for n in names:
        cfg = config(os.path.join(cap, n + '.out')); B = load(os.path.join(cap, n + '.va.ta3d'))
        d = rd(B, 0x8000020c00, 4)                                           # descriptor pairs (operand)
        if cfg.get('inatt') == '1':                                          # attachment read: 32x32 target entry
            fmt = 'r32f' if cfg.get('inattk') == '2' else 'bgra8' if cfg.get('format') == 'bgra8' else 'rgba8'
            if cfg.get('tex') == '1': d = [d[2]]                             # i06: pair (texture) first, then target
            img = TEXSTATE + 16 * d[0]
            cmp('image', n, rd(B, img, 8), sampled_image(32, 32, 0, fmt))
            if cfg.get('tex') != '1': continue
            d = rd(B, 0x8000020c00, 2)
        if cfg.get('tex') != '1': continue
        fmt = tfmt(cfg, os.path.join(cap, n + '.out'))
        swz = cfg.get('swz', 'rgba')
        pitch = texlayout(os.path.join(cap, n + '.out')) if cfg.get('textiling') == '1' else None
        img = TEXSTATE + 16 * d[0]; got = rd(B, img, 8)
        va = got[2] | (got[3] & 0xff) << 32                                  # operand: the vendor's allocation
        cmp('image', n, got, sampled_image(int(cfg['texw']), int(cfg['texh']), va, fmt, swz, pitch))
        cmp('sampler', n, rd(B, TEXSTATE + 16 * d[1], 4),
            sampler(int(cfg['magf']), int(cfg['minf']), int(cfg['mipmode']), int(cfg['addru']), int(cfg['addrv']),
                    bias=float(cfg['lodbias']), maxlod=float(cfg['maxlod']), aniso=int(cfg['aniso']),
                    unnorm=int(cfg['unnorm']), border=int(cfg['border'])))
        if cfg.get('tex2') in ('1', '2'):
            d2 = rd(B, 0x8000020c08, 2); w2, h2 = map(int, re.findall(r'tex2=(\d+)x(\d+)', open(os.path.join(cap, n + '.out')).read())[0])
            got = rd(B, TEXSTATE + 16 * d2[0], 8); va = got[2] | (got[3] & 0xff) << 32
            cmp('image', n, got, sampled_image(w2, h2, va))
            if cfg.get('tex2') == '1':                                       # own sampler: captri's clamp/nearest
                cmp('sampler', n, rd(B, TEXSTATE + 16 * d2[1], 4), sampler(u=2, v=2))
    print()
    for kind in ('image', 'sampler'):
        for part in ('fit', 'held-out'):
            t = tot.get((kind, part))
            if t: print('%-8s %-9s objects %3d/%-3d words %4d/%d (%d words not built)' % (kind, part, *t))
    return 1 if fails else 0


def checkraw(d):
    """rawtex inputs (TEXTURE-NOTES 13): DIR/tri_va.bin from mkrawtex.py. Checks that the image entry at 0xf000010020 and
    the sampler entry at 0xf04000ffe0 are what sampled_image/sampler build for the capture's texture (linear 4x4 RGBA8,
    pitch 16, nearest, repeat), that every OLD word of DIR/*.set is in the input, and that the linear-target words are set."""
    B = load(os.path.join(d, 'tri_va.bin')); bad = 0
    def chk(name, a, want):
        nonlocal bad
        got = rd(B, a, len(want)); ok = got == want; bad += not ok
        print('%-14s %s %s' % (name, 'OK ' if ok else 'BAD', ' '.join('%08x' % x for x in got)))
    chk('image entry', 0xf000010020, sampled_image(4, 4, 0x8000371000, pitch=16))
    chk('sampler entry', 0xf04000ffe0, sampler())
    chk('target state', 0xf040011000, [0xf806029c, rd(B, 0xf040011004, 1)[0], 0x0036f000, 0x4007c080])
    for n in sorted(os.listdir(d)):
        if not n.endswith('.set'): continue
        for l in open(os.path.join(d, n)):
            l = l.split('#')[0].split()
            if not l: continue
            a, k = int(l[0], 16), int(l[1], 16)
            chk(n + ' old', a, [int(x, 16) for x in l[2:2 + k]])
    print('checkraw: %d bad' % bad); return 1 if bad else 0


def texfix(caps, out):
    """Fixture for smelt-cmd's texstate.rs tests (word for word): one line per built entry of every capture with the
    texture-state pages dumped (cap6, cap9, cap9base): 'image W H FMT SWZ PITCH VA : 8 words' (PITCH 0 = optimal) and
    'sampler MAG MIN MIP U V BIAS MAXLOD ANISO UNNORM BORDER : 4 words'; the words are the dumped ones. Entries of the
    undecoded optimal 'other form' are left out. Vendor state words: write OUT into the scratchpad, never the repository."""
    L = []
    for cap in caps:
        for n in sorted(os.listdir(cap)):
            if not n.endswith('.out') or not os.path.exists(os.path.join(cap, n[:-4] + '.va.ta3d')): continue
            n = n[:-4]; o = os.path.join(cap, n + '.out'); cfg = config(o)
            if cfg.get('tex') != '1' or cfg.get('inatt') == '1': continue
            B = load(os.path.join(cap, n + '.va.ta3d')); d = rd(B, 0x8000020c00, 2)
            if not d or rd(B, TEXSTATE + 16 * d[0], 8) is None: continue
            fmt = tfmt(cfg, o); swz = cfg.get('swz', 'rgba')
            pitch = texlayout(o) if cfg.get('textiling') == '1' else None
            got = rd(B, TEXSTATE + 16 * d[0], 8); va = got[2] | (got[3] & 0xff) << 32
            w, h = int(cfg['texw']), int(cfg['texh'])
            if SFMT[fmt][0] is None:
                print('MEASURE %s %s %dx%d pitch %s: %s' % (n, fmt, w, h, pitch, ' '.join('%08x' % x for x in got)))
            elif None not in sampled_image(w, h, va, fmt, swz, pitch) and fmt != 'astc':
                L.append('image %d %d %s %s %d %#x : %s  # %s' % (w, h, fmt, swz, pitch or 0, va, ' '.join('%08x' % x for x in got), n))
            sw = rd(B, TEXSTATE + 16 * d[1], 4)
            L.append('sampler %s %s %s %s %s %s %s %s %s %s : %s  # %s' % (cfg['magf'], cfg['minf'], cfg['mipmode'], cfg['addru'], cfg['addrv'],
                     cfg['lodbias'], cfg['maxlod'], cfg['aniso'], cfg['unnorm'], cfg['border'], ' '.join('%08x' % x for x in sw), n))
    open(out, 'w').write('\n'.join(L) + '\n'); print('%d fixture lines -> %s' % (len(L), out)); return 0


def main(a):
    if not a: print(__doc__); return 1
    if a[0] == 'check': return check(a[1])
    if a[0] == 'check6': return check6(a[1])
    if a[0] == 'checkraw': return checkraw(a[1])
    if a[0] == 'texfix': return texfix(a[2:], a[1])
    if a[0] == 'simage':
        fmt = a[a.index('--fmt') + 1] if '--fmt' in a else 'rgba8'
        swz = a[a.index('--swz') + 1] if '--swz' in a else 'rgba'
        pitch = int(a[a.index('--linear') + 1], 0) if '--linear' in a else None
        va = int(a[a.index('--va') + 1], 0) if '--va' in a else 0x8000371000
        print(' '.join('--------' if x is None else '%08x' % x
                       for x in sampled_image(int(a[1]), int(a[2]), va, fmt, swz, pitch))); return 0
    if a[0] == 'sampler':
        g = lambda k, d, f=int: f(a[a.index(k) + 1]) if k in a else d
        print(' '.join('%08x' % x for x in sampler(g('--mag', 0), g('--min', 0), g('--mip', 0), g('--u', 0), g('--v', 0),
              bias=g('--bias', 0.0, float), maxlod=g('--maxlod', 0.0, float), aniso=g('--aniso', 1),
              unnorm=int('--unnorm' in a), border=g('--border', 4)))); return 0
    if a[0] == 'image':
        w, h = int(a[1]), int(a[2]); fmt = 'rgba8'; va = 0x8000372000
        if '--fmt' in a: fmt = a[a.index('--fmt') + 1]
        if '--va' in a: va = int(a[a.index('--va') + 1], 0)
        print(' '.join('%08x' % x for x in image_state(w, h, va, fmt))); return 0
    if a[0] == 'scissor':
        print(' '.join('%08x' % x for x in scissor(*map(int, a[1:5])))); return 0
    if a[0] == 'stream':
        d0 = dict(sh=[0x1db0, 0x10006, 0x1f040], vs=[0x10001da8, 0x400004, 0x1f000], st=0x8000375110,
                  header=0x00ff0d87, count=3, first=0, index=None)
        d1 = dict(d0, sh=[0x1db0, 0x10006, 0x1f090], st=0x80003752a0, header=0x80)
        for ds in ([d0], [d0, d1]):
            s, o = stream(ds, (0, 0, 32, 32), (32, 32))
            print('stream', ' '.join('%08x' % x for x in s))
            for ad, ws in o.items(): print('  %#x %s' % (ad, ' '.join('%08x' % x for x in ws)))
        return 0
    print(__doc__); return 1


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
