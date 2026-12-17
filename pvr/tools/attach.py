#!/usr/bin/env python3
"""Several colour attachments and in-place reads (pvr/ATTACH-NOTES.md): builders, feature extraction, check.

  attach.py mine CAPDIR NAME...     per run: per-pixel program (through the DOUTU at 0xda0001db80), end-of-tile program,
                                    reload program, clear DMA words (all words, nothing interpreted)
  attach.py eot ATT...              end-of-tile program words; ATT = slot:fmt[:t] (t = not stored), fmt rgba8 bgra8 rgba16f r32f
  attach.py predict ATT...          every feature the rules predict for one attachment list
  attach.py check CAPDIR [--held NAMES] [--only NAMES]
                                    rebuild the features for every capture whose .out has a CONFIG10/CONFIG6 natt line
                                    and compare; fit and held-out counted apart. 'unknown' (no rule) is not scored.

Vendor bytes are read from the captures at run time. The per-attachment store words below are a LOOKUP of what cap6
measured ([meas]); they are not decoded, and a (slot, format) pair not in the table is reported as unknown, never guessed.
"""
import os, re, struct, sys

WORDS = {'rgba8': 1, 'bgra8': 1, 'rgba16f': 2, 'r32f': 1}          # 32-bit words per pixel [meas: clear DMA count]
FMTN = ['rgba8', 'bgra8', 'rgba16f', 'r32f']
# store group words 0, 1/2, 4 (the 0x19c triple), [meas cap6]; key (slot, fmt); rgba8 = bgra8 at slot 0 (a02 vs a01)
STORE = {(0, 'rgba8'): (0x80000400, 0x0080019c, 0x80004420, 0x0000419c),
         (0, 'bgra8'): (0x80000400, 0x0080019c, 0x80004420, 0x0000419c),
         (1, 'rgba16f'): (0x80000404, 0x0410019c, 0x80004420, 0x0000219c),
         (2, 'r32f'): (0x80000402, 0x6460019c, 0x80004428, 0x0000c19c)}
WRAP0, WRAP1 = (0x0000025c, 0x83800000), (0x0000025c, 0x93800000)   # [const] around 2+ store groups
TILE_READ = {(0, 'rgba8'): 0x802008ac, (0, 'bgra8'): 0x802008ac, (2, 'r32f'): 0x802088ac}   # [meas] i01-i06


def parse(atts):
    out = []
    for a in atts:
        f = a.split(':'); out.append((int(f[0]), f[1], len(f) > 2 and f[2] == 't'))
    return out


def store_group(slot, fmt, k, last):
    """One store group; None if (slot, fmt) was never measured."""
    s = STORE.get((slot, fmt))
    if s is None: return None
    w = [0x0000019c, s[0], s[1], s[2], s[3], 0x80010400]
    if k: w.append(0x8000021c)                                     # [meas] before every group but the first
    w += [0x000050aa if last else 0x000010aa, 0x21000030, 0x8000000e]   # bit 14 = last store [fit k00 a01 a02]
    return w


def eot(atts):
    st = [(s, f) for s, f, t in atts if not t]
    gs = [store_group(s, f, k, k == len(st) - 1) for k, (s, f) in enumerate(st)]
    if any(g is None for g in gs): return None
    w = [x for g in gs for x in g]
    if len(st) > 1: w = list(WRAP0) + w + list(WRAP1)
    return w + [0x8000031c]


def predict(atts, inattk=None):
    p = {'n_store': sum(not t for _, _, t in atts),
         'clear_words': sum(WORDS[f] for _, f, _ in atts),
         'dma2_dest': 2 * (len(atts) - 1) if len(atts) > 1 else None,
         'reload_samples': len(atts),
         'eot': eot(atts)}
    if inattk is not None:
        f = [f for s, f, _ in atts if s == inattk][0]
        p['tile_read'] = TILE_READ.get((inattk, f))
    return p


# ---- reading captures -----------------------------------------------------------------------------------------------
def load(p):
    d = open(p, 'rb').read(); o = 0; B = {}
    while o + 24 <= len(d):
        a, ln, fl = struct.unpack('<QQQ', d[o:o + 24]); o += 24; B[a] = d[o:o + ln]; o += ln
    return B


def rd(B, a, n):
    for b, x in B.items():
        if b <= a and a + 4 * n <= b + len(x): return list(struct.unpack('<%dI' % n, x[a - b:a - b + 4 * n]))
    return None


def SAMP(x): return x >> 27 == 0x10 and x & 0xffff == 0x0100 and (x >> 16) & 0xf == 0xd   # sample group word 3 [meas]


ENDS = (0x8000031c, 0x80000b1c, 0x8000071c)


def prog(B, a):
    w = rd(B, a, 64) or []; o = []
    for v in w:
        o.append(v)
        if v in ENDS: break
    return o


def blocks(B):
    for va, x in B.items():
        if not (0xe000249000 <= va < 0xe00024b000 or va <= 0xe000249000 < va + len(x)): continue
        for off in range(0, len(x), 0x80):
            a = va + off
            if not 0xe000249000 <= a < 0xe00024b000: continue
            w = list(struct.unpack('<32I', x[off:off + 128]))
            while w and w[-1] == 0: w.pop()
            if w: yield a, w


def features(B):
    f = {}
    d = rd(B, 0xda0001db80, 2)
    pp = prog(B, 0xe000000000 + 4 * d[0]) if d else []
    f['pp'] = pp
    if pp and pp[0] == 0x800101dc and pp[1] & 0xff == 0xac: f['tile_read'] = pp[1]
    rel = []
    for a, w in sorted(blocks(B)):
        if 0x80040000 in w and any(SAMP(x) for x in w): rel.append(w)
    f['eot'] = eot_join(B)
    f['n_store'] = f['eot'].count(0x21000030) if f['eot'] else None
    f['reload_samples'] = max((sum(SAMP(x) for x in w) for w in rel), default=0)
    # PDS data after the end-of-tile DOUTU address word (0x92800 = 0xe00024a000 >> 2): first DMA = clear colours,
    # second = one word at ao dest [meas]
    for base in (0xda0001f000, 0xda00020000):
        w = rd(B, base, 0x40) or []
        if 0x00092800 in w:
            dm = [x for x in w[w.index(0x00092800):] if x >> 24 == 0x90][:2]
            if dm: f['clear_words'] = dm[0] & 0xfff
            if len(dm) > 1: f['dma2_dest'] = (dm[1] >> 12) & 0xfff
            break
    return f


def eot_join(B):
    """End-of-tile program: starts with `0000019c 80000400` or the wrap word, contains 0x8000000e, no 010054aa."""
    for a, w in sorted(blocks(B)):
        if (w[:2] == [0x0000019c, 0x80000400] or w[:2] == list(WRAP0)) and 0x8000000e in w and 0x010054aa not in w:
            return prog(B, a)
    return None


def config(outp):
    t = open(outp, errors='replace').read()
    natt = re.search(r'natt=(\d+)', t); atts = []
    fm = re.search(r'CONFIG10 fmt0=\d+ trmask=0x([0-9a-f]+) ldmask=\S+ dcmask=\S+ stmask=0x([0-9a-f]+) afmt=(\d+),(\d+),(\d+)', t)
    n = int(natt[1]) if natt else 1
    bgra = 'format=bgra8' in t
    if fm:
        tr, sm = int(fm[1], 16), int(fm[2], 16); af = [int(fm[i]) for i in (3, 4, 5)]
    else:
        c6 = re.search(r'attfmts=(\d+),(\d+) transient=(\d+)', t)
        af = [0] + ([int(c6[1]), int(c6[2])] if c6 else [0, 0]); tr = (((1 << n) - 1) & ~1) if c6 and c6[3] == '1' else 0; sm = 0
    for i in range(n):
        f = FMTN[af[i]] if i else ('bgra8' if bgra and af[0] == 0 else FMTN[af[0]])
        atts.append((i, f, bool((tr | sm) >> i & 1)))
    ik = re.search(r'inatt=1 inattk=(\d+)', t)
    return atts, (int(ik[1]) if ik else None)


def check(cap, held=(), only=None):
    score = {'fit': [0, 0], 'held': [0, 0]}
    for fn in sorted(os.listdir(cap)):
        if not fn.endswith('.va.ta3d'): continue
        n = fn[:-8]
        if only and n not in only: continue
        if not os.path.exists(os.path.join(cap, n + '.out')): continue
        atts, ik = config(os.path.join(cap, n + '.out'))
        pr = predict(atts, ik); me = features(load(os.path.join(cap, fn)))
        k = 'held' if n in held else 'fit'; bad = []
        for key, v in pr.items():
            if v is None: continue
            score[k][1] += 1
            if me.get(key) == v: score[k][0] += 1
            else: bad.append('%s want %s got %s' % (key, fmt(v), fmt(me.get(key))))
        print('%-12s %-4s %s' % (n, k, 'ok' if not bad else '; '.join(bad)))
    for k, (r, t) in score.items(): print('%s: %d/%d features right' % (k, r, t))
    return score


def fmt(v): return ' '.join('%08x' % x for x in v) if isinstance(v, list) else ('%08x' % v if isinstance(v, int) and v > 0xffff else str(v))


def main(a):
    if not a: print(__doc__); return 2
    if a[0] == 'eot': w = eot(parse(a[1:])); print(fmt(w) if w else 'unknown (slot/format pair not measured)'); return 0
    if a[0] == 'predict':
        for k, v in predict(parse(a[1:])).items(): print(k, fmt(v) if v is not None else 'unknown')
        return 0
    if a[0] == 'mine':
        for n in a[2:]:
            f = features(load(os.path.join(a[1], n + '.va.ta3d'))); print(n)
            for k, v in f.items(): print('  %-14s %s' % (k, fmt(v)))
        return 0
    if a[0] == 'check':
        held = a[a.index('--held') + 1].split(',') if '--held' in a else ()
        only = a[a.index('--only') + 1].split(',') if '--only' in a else None
        check(a[1], held, only); return 0
    print(__doc__); return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
