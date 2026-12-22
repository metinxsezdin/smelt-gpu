#!/usr/bin/env python3
"""Reads capture package capui1 (pvr/sh/gencapui.py): what the vendor does for passes shaped like iOS's own UI passes. Notes: pvr/UICAP-NOTES.md.

usage: uicap_read.py CAPDIR... [JOB...] [-v]   scores every job, then prints the cells: CONFIRMED, OPEN (why) or CONTRADICTED (where)
       uicap_read.py CAPDIR --predict          the predictions as the generator froze them in pred.txt (no capture is read)
       uicap_read.py CAPDIR --pair A B         every word of the TA and 3D commands and of the pass's PDS data that differs between two log jobs
       uicap_read.py --grabs                   the tile rule against the recorded grabs of iOS's runtime ($PVRSP/hybrid/shadow1/kick)
       uicap_read.py --mask                    the loaders' descriptors in the same grabs against the tile words the loaders write
  --as-dyn     take every pass as one of iOS's runtime (a test of this tool: captri's older packages must then be CONTRADICTED)
  UICAP_FLIP=N flips bit 0 of the N-th word of every texture dump (a test of this tool)

CONFIRMED: every job of the cell PASS, nothing against the prediction, and 3 or more values. A missing, FAIL or SKIP job leaves the cell OPEN.
Older packages count: a job line needs captri's options, a capture its .out and .va.ta3d or .log + .map.ta3d.
Rules are marked by where they come from: [grabs] recorded passes of iOS's runtime, [cap] captri captures, [mesa] only a hint from open source.
Program words are the vendor's: this tool compares them (hashes, tile words) and does not print them.
"""
import hashlib, os, re, struct, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import attach, capmap

WORDS = {'rgba8': 1, 'bgra8': 1, 'r32f': 1, 'rgba16f': 2, 'rg32f': 2, 'bgra8srgb': 2, 'a2r10': 2, 'a2b10': 2}   # sRGB and 10 bits: two words in the tile [cap: capfmt, capfmt81]
USC, PDS, EOT = 0xe000000000, 0xda00000000, 0xe00024a000
STATE, IMAGE = 0xf040011000, 0xf000010020   # colour 0's image state; the first texture's entry
FETCH = (0x0000029c, 0x80040000)            # the end of every loader's fetch [grabs, capshare1]; its first tile write comes next


# ---- rules -----------------------------------------------------------------------------------------------------------
def off_pass(f):
    """A VkRenderPass: slot order, each at the lowest free place aligned to its size [cap: ATTACH-NOTES 8.2]."""
    used, out = set(), []
    for x in f:
        n, o = WORDS[x], 0
        while any(o + i in used for i in range(n)): o += n
        out.append(o); used |= {o + i for i in range(n)}
    return out


def off_dyn(f):
    """iOS's runtime: the two-word formats first, then the others, each group in slot order [grabs: 14 of them over 2 format lists]."""
    out, o = [0] * len(f), 0
    for size in (2, 1):
        for i, x in enumerate(f):
            if WORDS[x] == size: out[i] = o; o += size
    return out


def pow2(n):
    p = 1
    while p < n: p *= 2
    return p


def twiddle(x, y, w, h):
    """Place of a texel in a w x h block, both powers of two: x in bit 0, y in bit 1; the longer side's rest above [cap: captw, sides 8..64]."""
    i, k = 0, 0
    while (1 << k) < min(w, h):
        i |= (x >> k & 1) << 2 * k | (y >> k & 1) << 2 * k + 1; k += 1
    return i | (x >> k if w > h else y >> k) << 2 * k


def level_offsets(w, h, n, bpp=4):
    """Byte offset of each level and of the end [mesa]: level 0 first, each level the padded size halved, no gaps."""
    out, o, w, h = [], 0, pow2(w), pow2(h)
    for l in range(n + 1): out.append(o); o += max(w >> l, 1) * max(h >> l, 1) * bpp
    return out


def level_pages(w, h, n):
    """The 4 KiB pages of an image with levels that hold a texel. The vendor backs these and no others: in the padded part of a level lie
    holes, and the memory (as the CPU maps it, or as a descriptor exports it) holds the backed ones in address order [cap: capui1, 5 sizes]."""
    p = set()
    for l, o in enumerate(level_offsets(w, h, n)[:n]):
        pw, ph = max(pow2(w) >> l, 1), max(pow2(h) >> l, 1)
        p |= {(o + 4 * twiddle(x, y, pw, ph)) >> 12 for y in range(max(h >> l, 1)) for x in range(max(w >> l, 1))}
    return sorted(p)


def entry(w, h, va, code, swz, w4, row=None, levels=1, base=0, view=1):
    """The 8 words of an image entry [cap], with the fields of several levels [grabs: 3, 4, 7, 9, 10 more levels; first level 0 to 3]."""
    return [((w - 1) & 31) << 27 | code << 15 | swz << 3 | (1 if row is None else 4), (w - 1) >> 5 | (h - 1) << 10, va & 0xffffffff,
            0x40000000 | (1 << 29 if levels > 1 else 0) | (0 if row is None else (row - 1) << 14) | va >> 32 & 0xff, w4 | (view - 1) << 10 | base, 0, 0, 0]


def swz(r, g, b, a): return r << 9 | g << 6 | b << 3 | a
FMT = {'rgba8': (0x0c, swz(0, 1, 2, 3), 0, 4), 'bgra8': (0x0c, swz(2, 1, 0, 3), 0x100, 4), 'rg8': (0x07, swz(0, 1, 5, 4), 0x200, 2), 'rgba16f': (0x1c, swz(0, 1, 2, 3), 0, 8)}

SCATTER = {16: 30, 17: 29, 18: 26, 19: 19, 20: 21, 21: 24, 22: 23, 23: 22, 24: 20, 25: 27}   # address bit -> bit of word 0 (smelt-cmd size.rs)
SCATTER_LO = {11: 8, 12: 6, 13: 5, 14: 4, 15: 3}   # address bit -> bit of word 1; bit 11 in one capture only (g_16x7_5of6)


def stored_at(w0, w1):
    """Bits 11 to 25 of the address an end-of-tile store names, and the bits of the two words no rule explains."""
    a = sum(1 << k for k, b in SCATTER.items() if w0 >> b & 1) | sum(1 << k for k, b in SCATTER_LO.items() if w1 >> b & 1)
    return a, (w0 & ~sum(1 << b for b in SCATTER.values()) & ~0xffff, w1 & ~sum(1 << b for b in SCATTER_LO.values()) & ~0x80000400)


# ---- a job and its capture ---------------------------------------------------------------------------------------------
class Job:
    def __init__(s, line, d):
        f = line.split(); s.name, s.mode, s.dir = f[0], f[1], d; s.kv = dict(x.split('=', 1) for x in f[2:])

    def n(s, k, d=0): return int(s.kv.get(k, d), 0) if isinstance(s.kv.get(k, d), str) else d
    def size(s): z = s.n('size', 32); return s.n('width', z), s.n('height', z)
    def formats(s):
        c0 = s.kv.get('fmt0') or s.kv.get('format', 'rgba8'); x = s.kv.get('attfmts', '').split(',')
        return ([c0] + [(x[i] if i < len(x) and x[i] else 'rgba8') for i in range(2)])[:s.n('natt', 1)]
    def stored(s): m = s.n('trmask') | s.n('stmask') | (6 if s.n('transient') else 0); return [i for i in range(s.n('natt', 1)) if not m >> i & 1]
    def loads(s): return s.n('ldmask') & 1

    def cell(s):
        k = s.kv
        if 'mipq' in k: return 'Q the driver and gralloc on images of several levels'
        if s.n('levels', 1) > 1 or 'ahbmip' in k:
            return 'M1 levels, uncompressed optimal image' if not ({'texexport', 'ahbmip'} & set(k) or k.get('textiling') == 'linear') else 'M2 levels, ' + (
                'AHardwareBuffer' if 'ahbmip' in k else 'exported memory' if 'texexport' in k else 'linear image')
        if s.n('tlevels', 1) > 1: return 'G a level as colour 0'
        if k.get('texfmt') == 'rg8' and k.get('textiling') == 'linear': return 'R RG8 in rows'
        if k.get('tex') == '1': return None
        if 'rg32f' in k.get('attfmts', ''): return 'Z tile words and loader of BGRA8 + RG32F + BGRA8 (depth and stencil words: --pair)'
        if s.formats()[0] == 'rgba16f' and s.n('dyn'): return 'H RGBA16F colour 0 with RGBA16F, in rows'
        return 'T tile words: dynamic rendering' if s.n('dyn') else 'T0 tile words: VkRenderPass'

    def load(s):
        p = os.path.join(s.dir, 'out', s.name)
        if not os.path.exists(p + '.out'): p = os.path.join(s.dir, 'blind', s.name)
        if not os.path.exists(p + '.out'): return 'not run'
        s.p, s.text = p, open(p + '.out', errors='replace').read()
        m = re.search(r'^RESULT (\w+)(.*)', s.text, re.M); s.result, s.why = (m[1], m[2].strip()) if m else ('none', '')
        s.B, s.cmd = {}, {}
        if os.path.exists(p + '.va.ta3d'): s.B = attach.load(p + '.va.ta3d')
        elif os.path.exists(p + '.log') and os.path.exists(p + '.map.ta3d'):
            s.B = capmap.gpu_buffers(p + '.log', p + '.map.ta3d')
            for l in open(p + '.log', errors='replace'):
                f = l.split()
                if l.startswith('CMD 130.10 '): x = bytes.fromhex(f[4]); s.cmd[f[2]] = struct.unpack('<%dI' % (len(x) // 4), x)
        return None

    def rd(s, a, n): return attach.rd(s.B, a, n)


def groups(w):
    """The store groups of an end-of-tile program: (format code, tile word, word 0, word 1)."""
    out, i = [], 2 if tuple(w[:2]) == (0x25c, 0x83800000) else 0
    while i + 6 <= len(w):
        if w[i] & 0xffff == 0x19c and w[i + 2] & 0xffff == 0x19c and w[i + 5] == 0x80010400:
            b = w[i + 2] >> 16; out.append((b & ~0x0850, b >> 6 & 1 | (b >> 4 & 1) << 1 | (b >> 11 & 1) << 2, w[i], w[i + 1])); i += 6
        else: i += 1
    return out


def loader(w):
    """(tile word of the first write after the fetch, sha) of a program that loads colour 0; None for another."""
    w = tuple(w); at = next((i for i in range(len(w) - 2) if w[i:i + 2] == FETCH), None)
    return None if at is None else ((w[at + 2] >> 18 & 1) << 1 | w[at + 2] >> 19 & 1, hashlib.sha256(struct.pack('<%dI' % len(w), *w)).hexdigest()[:12])


class Unread(Exception):
    """The dump lacks what a check needs: the job says nothing, and its cell stays open."""


def eot(j):
    """The pass's end-of-tile program: named by the per-render PDS data the 3D command points to, else at the usual place."""
    d3 = j.cmd.get('3D'); d = j.rd(PDS + d3[0x54 // 4], 1) if d3 else None
    for a in ([USC + 4 * d[0]] if d else []) + [EOT]:
        g = groups(attach.prog(j.B, a))
        if g: return g
    raise Unread('no end-of-tile program where the 3D command names it or at the usual place')


def pair(a, b):
    for part in ('TA', '3D'):
        for i, (x, y) in enumerate(zip(a.cmd.get(part, ()), b.cmd.get(part, ()))):
            if x != y: print('%s +%#05x  %08x -> %08x' % (part, 4 * i, x, y))
    for what, at, n in (('descriptors and code', 0xda0001d600, 0x100), ('PDS data', 0xda0001f000, 0x60), ('colour 0 state', STATE, 20), ('spill state', 0xf040010000, 24)):
        x, y = a.rd(at, n), b.rd(at, n)
        for i, (p, q) in enumerate(zip(x or [], y or [])):
            if p != q: print('%s %#x  %08x -> %08x' % (what, at + 4 * i, p, q))


# ---- predictions ---------------------------------------------------------------------------------------------------------
def predict(j, as_dyn=False):
    """What the reader will hold a job against, as text (pred.txt) and as values."""
    c, p = j.cell() or '', {}
    if c[:2] in ('T ', 'T0', 'H ', 'Z ', 'G ') or (as_dyn and c[:1] == 'T'):
        f = j.formats(); o = (off_dyn if j.n('dyn') or as_dyn else off_pass)(f)
        p['tile'] = [o[i] for i in j.stored()]
        if not (j.n('dcmask') or j.n('trmask') or j.n('stmask') and not j.n('zclr')): p['mask'] = sum(((1 << WORDS[x]) - 1) << a for x, a in zip(f, o))
        if j.loads(): p['loads at'] = o[0]
    if c[:1] == 'H':
        w, h = j.size(); p['state'] = [((w - 1) & 31) << 27 | 0x000e029c, (w - 1) >> 5 | (h - 1) << 10, None, 0x40000000 | (w - 1) << 14 | 0x80, 0]
    if c[:1] == 'G':
        w, h = j.size(); l, n = j.n('tlevel'), j.n('tlevels'); p['level at'] = level_offsets(w << l, h << l, n)[l]
    if c[:2] in ('M1', 'M2') and 'ahbmip' not in j.kv:
        w, h, n = j.n('texw', 1), j.n('texh', 1), j.n('levels', 1)
        code, sw, w4, _ = FMT[j.kv.get('texfmt', 'rgba8')]; row = w if j.kv.get('textiling') == 'linear' else None
        p['entry'] = entry(w, h, 0, code, sw, w4, row, n, j.n('baselv'), j.n('viewlv', n - j.n('baselv')))
        if row is None: p['levels at'] = level_offsets(w, h, n)[:n]
    if c[:1] == 'R':
        w, h = j.n('texw'), j.n('texh'); code, sw, w4, _ = FMT['rg8']; p['entry'] = entry(w, h, 0, code, sw, w4, w)
    return p


def text(p):
    x = lambda v: 'none' if v is None else '%08x' % v
    return '; '.join('%s %s' % (k, ' '.join(x(i) if k in ('entry', 'state') else hex(i) if k == 'levels at' else str(i) for i in v) if isinstance(v, list) else hex(v) if k in ('mask', 'level at') else v)
                     for k, v in p.items()) or 'nothing (a question)'


# ---- scoring: (wrong, said) ----------------------------------------------------------------------------------------------
def score_pass(j, p):
    bad, say, pp = [], [], None
    g = eot(j); d3 = j.cmd.get('3D')
    say.append('colour 0 at tile word %d, stores %s' % (g[0][1], [(hex(a), b) for a, b, _, _ in g]))
    if [x[1] for x in g] != p['tile']: bad.append('tile words %s, predicted %s' % ([x[1] for x in g], p['tile']))
    if d3 and len(d3) > 0x1e8 // 4:
        d = j.rd(PDS + d3[0x1c8 // 4], 2)
        if d and d[1] >> 16:
            say.append('mask %x' % (d[1] >> 16)); pp = loader(attach.prog(j.B, USC + 4 * d[0]))
            if 'mask' in p and d[1] >> 16 != p['mask']: bad.append('tile mask %x, predicted %x' % (d[1] >> 16, p['mask']))
        if j.loads():
            say.append('loads at %s, program %s' % pp if pp else 'no loader found')
            if not pp or pp[0] != p['loads at']: bad.append('loads at tile word %s, predicted %d' % (pp and pp[0], p['loads at']))
            r = os.path.join(os.environ.get('PVRSP', ''), 'hybrid', {0: 'ui/reload3.bin', 2: 'ui-refusals/reload2.bin'}.get(pp[0] if pp else -1, '-'))
            if pp and os.path.exists(r): say.append('the program is%s %s' % ('' if hashlib.sha256(open(r, 'rb').read()).hexdigest()[:12] == pp[1] else ' not', os.path.basename(r)))
    s = j.rd(STATE, 8)
    if 'state' in p and j.loads(): # a cleared colour 0 has no image state before the copy back
        if not s or not any(s): raise Unread('no image state')
        bad += ['image state +%#x %08x, predicted %08x' % (4 * i, a, b) for i, (a, b) in enumerate(zip(s, p['state'])) if b is not None and a != b]
    if 'level at' in p:
        m = re.search(r'TARGETLEVEL \d+ of \d+: (\d+) words written, (0x\w+) to (0x\w+) of (0x\w+)', j.text); w, h = j.size(); a, rest = stored_at(*g[0][2:4])
        n = j.n('tlevels'); base = min((v for v, x in j.B.items() if v >> 32 == 0x80 and x[:4] == b'ZZZZ'), default=None)
        if base is None: raise Unread('the image is not in the dump')
        want = base + p['level at'] & 0x3fff800; say.append('image at %#x; the store names address bits %#x, unexplained %x %x' % (base, a, *rest))
        if a != want or any(rest): bad.append('the store names address bits %#x (unexplained %x %x), predicted %#x' % (a, *rest, want))
        if not m: raise Unread('the image was not mapped: where the level lies is not known')
        else:
            say.append('written %s to %s of %s, %s words' % (m[2], m[3], m[4], m[1])); l = j.n('tlevel'); at = 4096 * level_pages(w << l, h << l, n).index(p['level at'] >> 12) + p['level at'] % 4096
            if int(m[2], 16) != at or int(m[1]) != w * h: bad.append('written from %s, %s words; predicted %#x of the backed pages, %d words' % (m[2], m[1], at, w * h))
    return bad, say


def texels(raw, w, h, n, bgra):
    """What a dump of a pattern=lvl texture shows: {level: {(x, y): word index}} for every texel that names itself."""
    out = [{} for _ in range(n)]
    for i, v in enumerate(struct.unpack('<%dI' % (len(raw) // 4), raw[:len(raw) // 4 * 4])):
        if v >> 24 != 0xff: continue
        r, g, b = (v >> 16 & 255, v >> 8 & 255, v & 255) if bgra else (v & 255, v >> 8 & 255, v >> 16 & 255)
        l, x, y = b >> 4, r | (b & 3) << 8, g | (b >> 2 & 3) << 8
        if l < n and x < max(w >> l, 1) and y < max(h >> l, 1): out[l].setdefault((x, y), i)
    return out


def score_levels(j, p):
    bad, say = [], []; w, h, n = j.n('texw', 1), j.n('texh', 1), j.n('levels', 1)
    m = re.search(r'TEXLEVELS.*', j.text); say += [m[0]] if m else []
    m = re.search(r'AHB levels (\d+) stride.*', j.text)
    if m: n = int(m[1]); say.append(m[0])
    e = j.rd(IMAGE, 8)
    if e is None or not any(e): raise Unread('no image entry')
    else:
        say.append('entry ' + ' '.join('%08x' % x for x in e))
        if 'entry' in p:
            bad += ['entry +%#x %08x, predicted %08x' % (4 * i, a, b) for i, (a, b) in enumerate(zip(e, p['entry'])) if (a & ~0xff if i == 3 else a) != b and i != 2]
            if e[3] & 0x2000: bad.append('the image is compressed')
    for l, o, r in re.findall(r'TLVLAYOUT (\d+) offset (\w+) .*rowPitch (\w+)', j.text): say.append('level %s at %s, rows of %s bytes' % (l, o, r))
    base = e[2] | (e[3] & 255) << 32; end = base + level_offsets(w, h, n)[n]; raw = bytearray(end - base); got = set()
    for va, x in j.B.items():   # from the logger's dump, by GPU address; what is not mapped stays zero
        if base <= va < end:
            x = x[:end - va]; raw[va - base:va - base + len(x)] = x; got |= set(range(va - base >> 12, va - base + len(x) + 4095 >> 12))
    if not got and os.path.exists(j.p + '.tex'): raw = bytearray(open(j.p + '.tex', 'rb').read())
    if not any(raw):
        if bad: return bad, say
        raise Unread('no dump of the texture')
    if got:
        need = set(level_pages(w, h, n)); say.append('%d pages mapped, %d hold a texel%s' % (len(got), len(need), '' if got == need else ': NOT the same ones'))
        if got != need and any('levels at' == k for k in p): bad.append('other pages are mapped than those that hold a texel')
    flip = os.environ.get('UICAP_FLIP')
    if flip: raw[4 * int(flip)] ^= 1
    at = texels(bytes(raw), w, h, n, j.kv.get('texfmt') == 'bgra8'); right = total = 0
    for l, t in enumerate(at):
        lw, lh = max(w >> l, 1), max(h >> l, 1); lo = min(t.values()) if t else None
        if len(t) != lw * lh: bad.append('level %d: %d of %d texels found' % (l, len(t), lw * lh))
        if lo is None: continue
        pw, ph = max(pow2(w) >> l, 1), max(pow2(h) >> l, 1)
        order = {'twiddled in %dx%d' % (pw, ph): lambda x, y: twiddle(x, y, pw, ph), 'twiddled in %dx%d' % (pow2(lw), pow2(lh)): lambda x, y: twiddle(x, y, pow2(lw), pow2(lh))}
        rows = t.get((0, 1), 0) - t.get((0, 0), 0)
        if rows > 0: order['rows of %d' % rows] = lambda x, y: y * rows + x
        fit = [k for k, f in order.items() if all(i == lo + f(x, y) for (x, y), i in t.items())]
        say.append('level %d (%dx%d) from %#x: %s' % (l, lw, lh, 4 * lo, fit[0] if fit else 'order not known'))
        if 'levels at' in p:
            o = p['levels at'][l] // 4; ok = sum(i == o + twiddle(x, y, pw, ph) for (x, y), i in t.items()); right += ok; total += lw * lh
            if ok != lw * lh: bad.append('level %d: %d of %d texels where predicted (%#x)' % (l, ok, lw * lh, 4 * o))
    if total: say.append('%d of %d texels where predicted' % (right, total))
    return bad, say


def score_rows(j, p):
    e = j.rd(IMAGE, 8)
    if not e or not any(e): raise Unread('no image entry')
    return ['entry +%#x %08x, predicted %08x' % (4 * i, a, b) for i, (a, b) in enumerate(zip(e, p['entry'])) if (a & ~0xff if i == 3 else a) != b and i != 2], ['entry ' + ' '.join('%08x' % x for x in e)]


def score(j, p):
    c = j.cell()[:1]
    if c == 'Q': return [], re.findall(r'^(MIP.*)', j.text, re.M)
    return score_levels(j, p) if c == 'M' else score_rows(j, p) if c == 'R' else score_pass(j, p)


# ---- the recorded grabs --------------------------------------------------------------------------------------------------
def grabs():
    import glob
    for g in sorted(glob.glob(os.environ['PVRSP'] + '/hybrid/shadow1/kick/*/smelt-grab/*/tri_va.bin')): yield g.split('/')[-4] + '/' + g.split('/')[-2][:40], attach.load(g)


def check_grabs():
    code = {0x80: 'bgra8', 0x400: 'rgba16f', 0x6420: 'r32f'}; seen = {}
    for n, B in grabs():
        g = [(code.get(a, hex(a)), b) for a, b, _, _ in groups(attach.prog(B, EOT))]
        if g: seen.setdefault(tuple(g), []).append(n)
    bad = 0
    for g, n in sorted(seen.items(), key=lambda x: -len(x[1])):
        f = [a for a, _ in g]; ok = all(x in WORDS for x in f) and off_dyn(f) == [b for _, b in g]; bad += not ok
        print('%3d grabs  %-34s at %-10s rule %s%s' % (len(n), ' + '.join(f), [b for _, b in g], 'right' if ok else 'WRONG', '' if off_pass(f) != off_dyn(f) else '  (a VkRenderPass has the same)'))
    return bad


def check_mask():
    """The high half of a loader's descriptor against the tile words the loader writes, where its writes are single known ones."""
    import collections
    T = collections.defaultdict(set)
    for n, B in grabs():
        P = {}
        for va, x in B.items():
            if va >> 32 != 0xe0: continue
            w = struct.unpack('<%dI' % (len(x) // 4), x)
            for i in range(0, len(w) - 24, 16):
                if w[i + 6:i + 8] == FETCH or w[i + 5:i + 7] == FETCH: P[(va - USC + 4 * i) >> 2] = attach.prog(B, va + 4 * i)
        for va, x in B.items():
            if va >> 32 != 0xda: continue
            w = struct.unpack('<%dI' % (len(x) // 4), x)
            for i in range(0, len(w) - 1, 4):
                if w[i] in P and 0 < w[i + 1] >> 16 < 0x100 and w[i + 1] & 0xffff in (2, 4, 6): T[(w[i + 1], loader(P[w[i]]), len(P[w[i]]))].add(n.split('/')[0])
    for (d, l, k), b in sorted(T.items(), key=lambda x: x[0][0]):
        if l: print('descriptor %08x: mask %2x, loader %s of %2d words writes tile word %d first, %d boots%s' % (d, d >> 16, l[1], k, l[0], len(b), '' if d >> 16 >> l[0] & 1 else '   NOT IN THE MASK'))


def main(a):
    flags, a = [x for x in a if x.startswith('-')], [x for x in a if not x.startswith('-')]
    if '--grabs' in flags: return check_grabs()
    if '--mask' in flags: check_mask(); return 0
    if '--pair' in flags:
        L = {l.split()[0]: Job(l, a[0]) for l in open(os.path.join(a[0], 'jobs.txt')) if l.strip() and l[0] != '#'}; x, y = L[a[1]], L[a[2]]
        e = x.load() or y.load(); print(e) if e else pair(x, y); return 0
    dirs = [x for x in a if os.path.isfile(os.path.join(x, 'jobs.txt'))]; names = [x for x in a if x not in dirs]
    if not dirs: print(__doc__); return 2
    jobs = [Job(l, d) for d in dirs for l in open(os.path.join(d, 'jobs.txt')) if l.strip() and not l.startswith('#')]
    jobs = [j for j in jobs if j.cell() and (not names or j.name in names)]
    if '--predict' in flags:
        for j in jobs: print('%-22s %s' % (j.name, text(predict(j))))
        return 0
    cells = {}
    for j in jobs:
        c = cells.setdefault(j.cell(), {'n': 0, 'open': [], 'bad': [], 'val': set()}); c['n'] += 1; p = predict(j, '--as-dyn' in flags); e = j.load()
        if e or j.result in ('SKIP', 'none') or not (j.B or j.cell()[0] == 'Q'):
            why = e or ('%s %s' % (j.result, j.why) if j.result in ('SKIP', 'none') else 'no dump'); c['open'].append('%s: %s' % (j.name, why)); print('%-22s %s' % (j.name, why)); continue
        if j.result not in ('PASS', 'QUERY'): c['open'].append('%s: picture %s' % (j.name, j.result))
        try: bad, say = score(j, p)
        except Unread as x: c['open'].append('%s: %s' % (j.name, x)); print('%-22s %-7s not read: %s' % (j.name, j.result, x)); continue
        c['bad'] += ['%s: %s' % (j.name, b) for b in bad]
        c['val'].add((tuple(j.formats()), j.size(), j.n('texw'), j.n('texh'), j.n('levels', 1), j.n('tlevel'), j.n('dyn'), j.loads()))
        print('%-22s %-7s %s' % (j.name, j.result, 'as predicted' if not bad else 'NOT as predicted'))
        for x in bad: print('      ! ' + x)
        if '-v' in flags or j.cell()[:1] in 'QMG' or bad:
            for x in say: print('        ' + x)
    print('\nCELLS')
    for n, c in sorted(cells.items()):
        few = len(c['val']) < 3 and n[:1] != 'Q'
        v = 'CONTRADICTED' if c['bad'] else 'OPEN' if c['open'] or few else 'ANSWERED' if n[:1] == 'Q' else 'CONFIRMED'
        print('%-13s%s: %d jobs, %d values' % (v, n, c['n'], len(c['val'])))
        for x in c['bad'][:8] + (['... %d more' % (len(c['bad']) - 8)] if len(c['bad']) > 8 else []): print('    against: ' + x)
        for x in c['open'] + (['fewer than 3 values'] if few else []): print('    open: ' + x)
    return 1 if any(c['bad'] for c in cells.values()) else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
