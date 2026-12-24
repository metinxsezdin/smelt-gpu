#!/usr/bin/env python3
"""Reads capture package capui2 (pvr/sh/gencapui2.py, pvr/capcover.c): the vendor's words for what Smelt still refuses of iOS's UI passes. Notes: pvr/UICAP-NOTES.md.

usage: uicover_read.py CAPDIR [JOB...] [-v]   scores every job, then prints the cells: CONFIRMED, OPEN (why) or CONTRADICTED (where)
       uicover_read.py CAPDIR --predict       the predictions as frozen in pred.txt (no capture is read)
       uicover_read.py CAPDIR --draws JOB     the state items of every draw beside what the draw asked for
       uicover_read.py CAPDIR --words JOB     the pass's own words: end-of-tile program, background, clear values, colour 0's state, both commands
       uicover_read.py CAPDIR --diff A B      every word of both commands that differs
A field counts as decoded with 3 or more values that all captures explain; a cell without a prediction is a QUESTION and can only be ANSWERED.
The vendor's programs are printed with --words only, never kept in git.
"""
import os, re, struct, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import attach, uicap_read as u

STREAM = 0xeb00002000
SETS = 0xf040010000                     # descriptor sets' arrays lie from here on; below are the driver's own copies of its image views
CELLS = {'m': 'M levels: blocks under 8 texels, sides over 512, RGBA16F', 'p': 'P second plane (set 2)', 't': 'T textures in rows: A2R10G10B10, RGBA16', 'l': 'L lines without indices', 'd': 'D depth and stencil',
         'b': 'B 10-bit colour 0 in rows', 'f': 'F RGBA16F + RG32F + BGRA8 (five tile words)', 'h': 'H RGBA16F + RG32F + RGBA16F (six tile words)', 'a': 'A ASTC 4x4', 's': 'S several samples, resolved', 'x': 'X many triangles', 'v': 'V many corners with a varying and vertex constants, as iOS has them',
         'o': 'O points', 'k': 'K line strips', 'q': 'Q lines with a varying', 'r': 'R triangles whose program writes a point size', 'j': 'J triangles, lines and points in one pass', 'e': 'E no draw at all', 'g': 'G the same passes with a draw'}
KIND = {'T': (0x00200080, 0x00fc0020, 0, 0, 1), 'S': (0x00280080, 0x00f80020, 0, 0, 1), 'L': (0x00080080, 0x01000020, 1, 1, 2), 'P': (0x00000080, 0x01000020, 4, 0, 1)}   # the draw's words; item 1 >> 28, item 21 bit 15, 0xed word 2 bits 8 and 9
ASTC = 0x62; A2R10 = 0x0e               # texture format codes: ASTC [cap6, 2 sizes]; A2R10G10B10 as the 10-bit target's state has it [capfmt], a guess for a texture
h = lambda w: ' '.join('%08x' % x for x in (w or []))


class Job(u.Job):
    def size(s): return s.n('w', 64), s.n('h', 64)
    def tsize(s): return s.n('tw', 64), s.n('th', 64)
    def cell(s): return CELLS[s.name[0]]
    def formats(s): return [s.kv.get('c0', 'bgra8')] + [x for x in s.kv.get('att', '').split(',') if x]
    def float(s, k): return float(s.kv.get(k, 0))


def bits(f): return struct.unpack('<I', struct.pack('<f', f))[0]


def predict(j):
    """What the reader holds a job against. A key that ends in '?' is a guess, no more."""
    p, k = {}, j.name[0]; w, hh = j.size(); tw, th = j.tsize(); n = j.n('levels', 1)
    if k == 'm':
        wide = j.kv.get('tfmt') == 'rgba16f'; code, sw, w4, bpp = u.FMT['rgba16f' if wide else 'bgra8']
        p['entry'] = u.entry(tw, th, 0, code, sw, w4, None, n, 0, n); p['levels at'] = u.level_offsets(tw, th, n, bpp)[:n]
    if k == 'a': p['entry'] = u.entry(tw, th, 0, ASTC, u.swz(0, 1, 2, 3), 0)[:7] + [0x10000]; p['blocks'] = 'twiddled in %dx%d blocks of 16 bytes' % (u.pow2((tw + 3) // 4), u.pow2((th + 3) // 4))
    if k == 't' and j.kv['tex'] == 'a2r10': p['entry?'] = u.entry(tw, th, 0, A2R10, u.swz(2, 1, 0, 3), 0x100, tw)
    if k == 'p' and j.n('sets', 3) == 3 and j.n('read2', 1): p['plane 1 at?'] = 'set 2 + 0x20 * %d, an RG8 entry in rows, set 2 named to the shader as set 1 is' % j.n('idx', 5)
    if k == 'l': p['draw'] = [0x00080080, 0x06000000, 0x01000020]; p['count'] = 2 * j.n('seg', 38)
    if k == 'q': p['draw'] = [0x00080080, 0x06000000, 0x01000020]; p['state'] = {1: (1 << 28, 1 << 28), 21: (1 << 15, 1 << 15)}
    if k == 'o': p['draw?'] = [0x00000080, 0x06000000, 0x01000020]; p['state?'] = {1: (0xf << 28, 4 << 28), 17: (1 << 18, 1 << 18)}
    if k == 'k': p['draw?'] = [0xff900080 if j.n('restart') else 0x00100080, 0x060000ff if j.n('restart') else 0x06000000]; p['state'] = {1: (1 << 28, 1 << 28), 21: (1 << 15, 1 << 15)}
    if k == 'j': p['draws'] = ' '.join('%s: %08x %08x item 1 %x item 21 %x entry %x' % ((x[0],) + KIND[x[0]]) for x in j.kv['mix'].split(',')); p['3D +0x44 and +0x48?'] = 'open'
    if k == 'r': p['draw'] = [0x00200080, 0x06000000, 0x00fc0020]; p['state'] = {1: (1 << 28, 0), 21: (1 << 15, 0)}
    if k in 'dfh' and j.kv.get('ds'):
        wp, hp = u.pow2(w), u.pow2(hh); c = lambda x: x.bit_length() - 1
        p['3D'] = {0x34: bits(j.float('dval')), 0x60: 0x460000, 0xe0: (c(wp) << 24 | c(hp) << 29) & 0xffffffff | 0x400000, 0xe4: c(hp) >> 3, 0xe8: hh - 1, 0xec: w - 1, 0x224: wp * hp * 8, 0x228: wp * hp * 8}
    if k in 'bfh' or (k in 'dlqokrj' and j.kv.get('att')): p['tile word'] = u.off_dyn(j.formats())[0]
    if k == 's': s = j.n('ms', 1); p['sample mask'] = (1 << s) - 1
    if k == 'v':
        p['TA'] = {0x5c: 0x10000}; p['spill'] = 0 if j.n('trans') else 1; p['3D bits'] = [0x10000001, 0] if j.n('trans') else [0x08000001, 0x80000]
    if k in 'eg':   # tri r05_clear against r02_base, 32x32: the one such pass whose commands were captured
        s = j.n('ms', 1); none = k == 'e'; load = j.n('load'); q = '?' if load or s > 1 else ''
        if none: p['stream' + q] = [0x0100c020]
        p['TA' + q] = dict.fromkeys((0x48, 0x4c, 0x50, 0x54, 0x5c), 0) if none else {0x48: 0x11f080, 0x4c: 0x80, 0x50: 0x11f100, 0x54: 0x80, 0x5c: 0x10000}
        p['3D' + q] = {0x98: 0, 0x9c: 0, 0xa0: 0, 0xa4: 0, 0xa8: 0, 0xac: 0} if none else {0x98: 0x11f080, 0xa0: 0x11f100, 0xa8: 0x11f100}
        if s == 1: p['3D' + q].update({0x44: 0x784000, 0x48: 0x784000} if none else {0x44: 0x787000, 0x48: 0x787000})
        if s == 1 and not load: p['tile word'] = u.off_dyn(j.formats())[0]
    if k == 'x': p['no partial render?'] = 'the commands differ from x_1000 in nothing but places'
    return p


def text(p):
    x = lambda v: 'none' if v is None else '%08x' % v
    mask = lambda v: ' '.join('item %d: %08x of %08x' % (i, w, m) for i, (m, w) in v.items())
    return '; '.join('%s %s' % (k, mask(v) if k[:5] == 'state' else ' '.join('+%#x=%08x' % i for i in v.items()) if isinstance(v, dict) else ' '.join(x(i) if k[:5] == 'entry' or k[:4] == 'draw' else hex(i) for i in v) if isinstance(v, list) else hex(v) if k in ('sample mask', 'spill') else v)
                     for k, v in p.items()) or 'nothing (a question)'


def vdm(j):
    """The control stream's words from its start, chunk gaps and all."""
    n = 0x400
    while n:
        w = j.rd(STREAM, n)
        if w: return list(w)
        n //= 2
    raise u.Unread('no control stream')


def states(j):
    """The state items of each draw: [{bit: words}], as the state blocks the stream points to have them. A block is the header, then the item of every bit set, in bit order (smelt-cmd multi.rs)."""
    LEN = {b: 1 for b in (0, 1, 2, 4, 7, 8, *range(16, 23))} | {10: 2, 11: 6, 23: 2}; w, out = vdm(j), []
    for i in range(len(w) - 1):   # a pointer: address >> 2, then 0x01sss020 with s bytes
        if w[i + 1] & 0xff000fff != 0x01000020 or not w[i]: continue
        n = (w[i + 1] >> 12 & 0xfff) // 4; b = j.rd(0x8000000000 + (w[i] << 2), n); items, k = {}, 1
        if not b: continue
        for bit in (x for x in range(32) if b[0] >> x & 1):
            if bit not in LEN: k = -99; break
            items[bit] = b[k:k + LEN[bit]]; k += LEN[bit]
        if k == n: out.append(items)
    return out


def entries(j, w, h):
    """Every image entry in the texture-state heap that says this size: (address, 8 words). Where set 1's array lies depends on what was made before it."""
    lo, w1, out = (w - 1) & 31, (w - 1) >> 5 | (h - 1) << 10, []
    for va, x in sorted(j.B.items()):
        if va >> 32 != 0xf0: continue
        v = struct.unpack('<%dI' % (len(x) // 4), x)
        out += [(va + 4 * i, v[i:i + 8]) for i in range(0, len(v) - 7, 8) if v[i + 1] == w1 and v[i] >> 27 == lo and v[i + 3] >> 28 == 4 or v[i + 1] == w1 and v[i] >> 27 == lo and v[i + 3] >> 28 == 6]
    return out


def drawn(j): return [dict(zip(('n', 'rect', 'z', 'colour', 'dc', 'dw', 'st', 'sc', 'sp', 'sf', 'sz', 'ref', 'rm', 'wm'), m)) for m in re.findall(
    r'^DRAW (\d+) rect (\S+) z (\S+) colour (\S+) depth compare (\d) write (\d) stencil (\d) compare (\d) pass (\d) fail (\d) depth-fail (\d) ref (\d+) read (\w+) write (\w+)', j.text, re.M)]


def against(have, want, name):
    return ['%s +%#x %08x, predicted %08x' % (name, 4 * i, a, b) for i, (a, b) in enumerate(zip(have, want)) if b is not None and i != 2 and (a & ~0xff if i == 3 else a) != b]


def score(j, p):
    bad, say, k = [], [], j.name[0]; tw, th = j.tsize(); n = j.n('levels', 1)
    if 'tex' in j.kv:
        found = entries(j, tw, th); idx = j.n('idx', 5)
        for a, w in found: say.append('entry of this size at %#x (an array that starts at %#x): %s' % (a, a - 0x20 * idx, h(w)))
        one = [w for a, w in found if (a - 0x20 * idx) & 0xfff == 0] or [w for _, w in found]   # an array starts a page, unless a small one shares it
        if not one: raise u.Unread('no image entry of this size')
        e = one[0]; want = p.get('entry') or p.get('entry?')
        if k != 'p' and len(set(one)) > 1: raise u.Unread('%d entries of this size: %s' % (len(one), '; '.join('%#x %s' % (a, h(w)) for a, w in found)))
        if want: bad += against(e, want, 'entry')
    if k in 'ma':
        unit = 16 if k == 'a' else 8 if j.kv.get('tfmt') == 'rgba16f' else 4; div = 4 if k == 'a' else 1; cw, ch = (tw + div - 1) // div, (th + div - 1) // div
        offs = u.level_offsets(cw, ch, n, unit); base = e[2] | (e[3] & 255) << 32; raw = bytearray(offs[n]); got = 0
        for va, x in j.B.items():
            lo, hi = max(va, base), min(va + len(x), base + offs[n])
            if lo < hi: raw[lo - base:hi - base] = x[lo - va:hi - va]; got += hi - lo
        if not got: raise u.Unread('no dump of the texture')
        right = total = 0
        for l in range(n):
            lw, lh = max(cw >> l, 1), max(ch >> l, 1); pw, ph = max(u.pow2(cw) >> l, 1), max(u.pow2(ch) >> l, 1); ok = 0
            for y in range(lh):
                for x in range(lw):
                    at = offs[l] + unit * u.twiddle(x, y, u.pow2(lw), u.pow2(lh));   # its own size, not the block's: capui2's 20x40
                    v = raw[at:at + unit]; name = (x & 255, y & 255, (x >> 8 & 3) | (y >> 8 & 3) << 2 | l << 4)
                    if k == 'a': ok += v == struct.pack('<8H', 0xfdfc, 0xffff, 0xffff, 0xffff, *(257 * c for c in name), 65535)
                    elif unit == 4: ok += v == bytes((name[2], name[1], name[0], 255))
                    else: ok += v == struct.pack('<4e', x, y, l, 1)
            right += ok; total += lw * lh; say.append('level %d (%dx%d in %dx%d) from %#x: %d of %d where predicted' % (l, lw, lh, pw, ph, offs[l], ok, lw * lh))
            if ok != lw * lh: bad.append('level %d: %d of %d where predicted' % (l, ok, lw * lh))
        say.append('%#x bytes of %#x in the dump, %d of %d right' % (got, offs[n], right, total))
    if k == 'p':   # where plane 1's entry lies, and who names the set: a block of one word a binding (the array's address >> 4), loaded by a DMA of the fragment's data
        rg = u.FMT['rg8'][0]; code = lambda w: w[0] >> 15 & 0xfff; two = [a - 0x20 * idx for a, w in found if a >= SETS and code(w) == rg]; base1 = [a - 0x20 * idx for a, w in found if a >= SETS and code(w) != rg]
        if len(base1) != 1 or len(two) != (j.n('sets', 3) == 3): raise u.Unread('%d entries of plane 0, %d of plane 1' % (len(base1), len(two)))
        want = u.entry(tw, th, 0, *u.FMT['rg8'][:3], tw)
        for a, w in found:
            if a >= SETS and code(w) == rg: bad += against(w, want, "plane 1's entry")
        words = lambda heaps: ((va, struct.unpack('<%dI' % (len(x) // 4), x)) for va, x in j.B.items() if va >> 32 in heaps)
        for base, label in [(b, 'set 1') for b in base1] + [(b, 'set 2') for b in two]:
            at = [va + 4 * i for va, w in words((0x80,)) for i, y in enumerate(w) if y == (base & 0xffffffff) >> 4]
            use = [(va + 4 * i, y, w[i + 2:i + 4]) for va, w in words((0xda,)) for i, y in enumerate(w[:-1]) if w[i + 1] & 0xff == 0x80 and 0x8000000000 | y in at]
            say.append("%s's array at %#x, named in %d blocks, loaded by %s" % (label, base, len(at), ['%#x: %08x, then %s' % (a, y, h(n)) for a, y, n in use]))
            if base & 0xfff: bad.append('%s would start at %#x' % (label, base))
            if bool(use) != (label == 'set 1' or bool(j.n('read2', 1))): bad.append('%s: %d DMAs name its block' % (label, len(use)))
    d3 = j.cmd.get('3D')
    if '3D' in p:
        if not d3: raise u.Unread('no 3D command')
        bad += ['3D +%#x %08x, predicted %08x' % (o, d3[o // 4], v) for o, v in p['3D'].items() if d3[o // 4] != v]
    if 'tile word' in p:
        g = u.eot(j); say.append('stores %s' % [(hex(a), b) for a, b, _, _ in g])
        if g[0][1] != p['tile word']: bad.append('colour 0 at tile word %d, predicted %d' % (g[0][1], p['tile word']))
    if k == 'l':
        w = vdm(j); at = [i for i in range(len(w)) if w[i] == p['draw'][0]]
        for i in at: say.append('draw words from %#x: %s' % (STREAM + 4 * i, h(w[max(i - 2, 0):i + 8])))
        if not any(w[i + 1] == p['draw'][1] and p['draw'][2] in w[i + 2:i + 6] for i in at): bad.append('no draw with the words of indexed lines')
    if k == 'j':
        w = vdm(j); at = [i for i in range(len(w) - 5) if w[i + 1] & 0xffffff00 == 0x06000000 and w[i] & 0xff == 0x80]; st = states(j); want = [KIND[x[0]] for x in j.kv['mix'].split(',')]; now = {}
        if len(at) != len(want) or len(st) != len(want): raise u.Unread('%d draws and %d states for %d' % (len(at), len(st), len(want)))
        for n, (i, x, y) in enumerate(zip(at, st, want)):
            now.update({b: v[0] for b, v in x.items()}); e = j.rd(0xed00000000 + 16 * (now[8] & 0xfff), 4)
            have = (w[i], w[i + 5], now[1] >> 28, now[21] >> 15 & 1, e[2] >> 8 & 3); say.append('draw %d %s: items %s, entry %#x %s' % (n, 'as predicted' if have == y else 'NOT', ' '.join('%d=%s' % (b, h(v)) for b, v in x.items() if b not in (10, 11)), now[8] & 0xfff, h(e)))
            if have != y: bad.append('draw %d: %08x %08x %x %x %x, predicted %08x %08x %x %x %x' % (n, *have, *y))
        say.append('3D +0x44 %08x, +0x48 %08x' % (d3[0x44 // 4], d3[0x48 // 4])); print('   ', j.kv['mix'][:60], 'ds' if 'ds' in j.kv else '', '->', say[-1])
    if k in 'qokr':   # the whole draw and every state item, for the questions
        w = vdm(j); d = p.get('draw') or p['draw?']; at = [i for i in range(len(w) - 1) if w[i + 1] & 0xffffff00 == 0x06000000 and w[i] & 0xff == 0x80]
        for i in at: say.append('draw words from %#x: %s' % (STREAM + 4 * i, h(w[max(i - 4, 0):i + 10])))
        if not any(w[i:i + 2] == d[:2] and (len(d) < 3 or d[2] in w[i + 2:i + 6]) for i in at): bad.append('no draw with the words %s' % h(d))
        st = states(j)
        for i, x in enumerate(st): say.append('state %d: %s' % (i, ' '.join('%d=%s' % (b, ','.join('%08x' % y for y in v)) for b, v in x.items())))
        for b, (m, v) in (p.get('state') or p['state?']).items():
            if not any(b in x and x[b][0] & m == v for x in st): bad.append('no state with item %d %08x of %08x' % (b, v, m))
    if k == 'v':
        m = re.findall(r'BR 130\.10 in=256 out=12 IN=(\w+)', open(j.p + '.log', errors='replace').read())[-1]; spill = int(struct.unpack_from('<Q', bytes.fromhex(m[:64]), 16)[0] != 0); ta = j.cmd['TA']
        bad += ['TA +%#x %08x, predicted %08x' % (o, ta[o // 4], v) for o, v in p['TA'].items() if ta[o // 4] != v]
        if spill != p['spill']: bad.append('a spill buffer in the kick: %d, predicted %d' % (spill, p['spill']))
        have = [d3[0x1f0 // 4], d3[0x220 // 4] & 0x80000]
        if have != p['3D bits']: bad.append('3D +0x1f0, +0x220 bit 19: %08x %x, predicted %08x %x' % (*have, *p['3D bits']))
    if k in 'eg':
        if not d3: raise u.Unread('no 3D command')
        w = vdm(j); term = 0x8000000000 + (w[0] << 2); say += ['stream ' + h(w[:6]), 'term ' + h(j.rd(term, 16)) if k == 'e' else '', '3D +0x44 %08x +0x48 %08x' % (d3[0x44 // 4], d3[0x48 // 4])]
        if k == 'e' and w[1] != 0x0100c020: bad.append('the stream is not the end word alone')
        for part in ('TA', '3D', 'TA?', '3D?'):
            if part != '3D': bad += ['%s +%#x %08x, predicted %08x' % (part, o, j.cmd[part[:2]][o // 4], v) for o, v in p.get(part, {}).items() if j.cmd[part[:2]][o // 4] != v]
    if k == 's' and p['sample mask'] not in vdm(j)[:0x40]: bad.append('no sample mask %#x in the stream\'s first words' % p['sample mask'])
    if k == 'd' and '-v' in sys.argv: say += ['draw %s asks %s' % (d['n'], d) for d in drawn(j)]
    return bad, say


def words(j):
    d3 = j.cmd['3D']; at = lambda o: d3[o // 4]
    print(' eot     ', h(j.rd(u.USC + 4 * j.rd(u.PDS + at(0x54), 1)[0], 32)))
    bd, pd = j.rd(u.PDS + at(0x1c8), 2), j.rd(u.PDS + at(0x1e0), 2); print(' bg      ', h(bd), '| partial', h(pd)); b = j.rd(u.PDS + at(0x1d0), 9)
    print(' bg data ', h(b)); print(' clear   ', h(j.rd(b[0] | b[1] << 32, b[2] & 0xfff))); print(' bg code ', h(j.rd(u.USC + 4 * bd[0], 32))); [print(' state   ', hex(a), h(x)) for a, x in entries(j, *j.size())]
    for part in ('TA', '3D'):
        for i in range(0, len(j.cmd[part]), 8): print(' %s +%#05x  %s' % (part, 4 * i, h(j.cmd[part][i:i + 8])))


def main(a):
    flags, a = [x for x in a if x.startswith('-')], [x for x in a if not x.startswith('-')]
    if not a or not os.path.isfile(os.path.join(a[0], 'jobs.txt')): print(__doc__); return 2
    jobs = [Job(l, a[0]) for l in open(os.path.join(a[0], 'jobs.txt')) if l.strip() and not l.startswith('#')]; by = {j.name: j for j in jobs}
    if '--predict' in flags:
        for j in jobs: print('%-20s %s' % (j.name, text(predict(j))))
        return 0
    if '--words' in flags or '--draws' in flags:
        for n in a[1:]:
            j = by[n]; e = j.load(); print('==', n, e or j.result)
            if e: continue
            if '--words' in flags: words(j)
            else:
                for i, s in enumerate(states(j)): print(' state block %d: %s' % (i, ' '.join('%d=%s' % (b, ','.join('%08x' % x for x in w)) for b, w in s.items() if b in (0, 1, 2, 4, 21))))
                for d in drawn(j): print(' draw', d)
        return 0
    if '--diff' in flags:
        x, y = by[a[1]], by[a[2]]; e = x.load() or y.load(); print(e) if e else u.pair(x, y); return 0
    cells = {}
    for j in jobs:
        if a[1:] and j.name not in a[1:]: continue
        c = cells.setdefault(j.cell(), {'n': 0, 'open': [], 'bad': [], 'val': 0, 'asked': False}); c['n'] += 1; p = predict(j); e = j.load(); c['asked'] |= not p or any(k.endswith('?') for k in p)
        if e or j.result in ('SKIP', 'none'): why = e or '%s %s' % (j.result, j.why); c['open'].append('%s: %s' % (j.name, why)); print('%-20s %s' % (j.name, why)); continue
        if j.result != 'PASS': c['open'].append('%s: picture %s' % (j.name, j.result))
        try: bad, say = score(j, p)
        except u.Unread as x: c['open'].append('%s: %s' % (j.name, x)); print('%-20s %-5s not read: %s' % (j.name, j.result, x)); continue
        c['bad'] += ['%s: %s' % (j.name, b) for b in bad]; c['val'] += 1
        print('%-20s %-5s %s' % (j.name, j.result, 'NOT as predicted' if bad else 'as predicted' if p else 'read'))
        for x in bad: print('      ! ' + x)
        if '-v' in flags or bad:
            for x in say: print('        ' + x)
    print('\nCELLS')
    for n, c in cells.items():
        v = ('GUESS WRONG' if c['asked'] else 'CONTRADICTED') if c['bad'] else 'OPEN' if c['open'] or c['val'] < 3 else 'ANSWERED' if c['asked'] else 'CONFIRMED'
        print('%-13s%s: %d jobs' % (v, n, c['n']))
        for x in c['bad'][:6]: print('    against: ' + x)
        for x in c['open']: print('    open: ' + x)
    return 1 if any(c['bad'] for c in cells.values()) else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
