#!/usr/bin/env python3
"""Offline field tests on the captured fragment programs (vendor bytes are read from the captures at run time, not stored here).

usage: frag_fields.py FRAGCAP_DIR [CAP2_DIR]
       FRAGCAP_DIR: batch 1 (an.txt written by fragcap/an.py, f00-f11)
       CAP2_DIR:    batch 2 (CAP2_DIR/runs.txt and CAP2_DIR/frag/bNN_*.va.ta3d, b00-b33); optional

Batch 1 (as before; train/test split fixed before looking at the test bytes in detail):
  train  f00 (slot model, S field 14/21/25) and f09 (A field of the float ALU form: bits 6, 12, 20)
  test   f10, f11: G1-G3 predicted from G0 + slot model + A field; f01-f03 whole programs from f00 + S.
Batch 2 (ISA-FRAG-NOTES.md sections 3-6):
  1. rounding: one model scored on every measured pixel byte of both batches
  2. predictions written in the notes BEFORE batch 2 (B field, bits 7/13, b12 composition, 0.3 fallback)
  3. source/negate/min-max/constant fields: rules coded from the DERIVE captures, scored on the CHECK captures.
     Caveat: all batch-2 bytes had been printed before the rules were written, so CHECK is a consistency check by
     script, not a blind prediction.
  4. per-pixel program / PDS: which program writes the pixel, DOUTI words (Mesa pdsc_douti_src0 layout)
"""
import glob, math, os, re, struct, sys
from fractions import Fraction


# ---------------------------------------------------------------- number model (also used by mkfpatch.py)
def f32(x): return struct.unpack('<f', struct.pack('<f', float(x)))[0]
def f16(x): return struct.unpack('<e', struct.pack('<e', float(x)))[0]   # round to nearest even


def unorm8(x):
    """Measured model (ISA-FRAG-NOTES 3.1): ALU result rounded once to f16 (nearest even), clamped, times 255 exact,
    rounded to nearest (half-up and half-even give the same bytes on all captures). Moves of an input are exact."""
    y = min(Fraction(1), max(Fraction(0), Fraction(f16(x))))
    return int(math.floor(y * 255 + Fraction(1, 2)))


def unorm8_f32_halfdown(x):   # the batch-1 model, kept for comparison
    y = f32(min(1.0, max(0.0, x)) * 255.0)
    return max(0, min(255, math.ceil(y - 0.5)))


def word(b): return sum((v & 255) << 8 * i for i, v in enumerate(b))
def chans(w): return [f32(((w >> 8 * i) & 255) / 255.0) for i in range(4)]


# ---------------------------------------------------------------- loaders
def load_an(d):
    L = {}
    for line in open(os.path.join(d, 'an.txt')):
        if line.startswith('=='): cur = line.split()[1].split('.')[0]
        m = re.match(r'\s+\[\d+\] e000249680 len \d+: (.*)', line)
        if m: L[cur] = [struct.unpack('<I', bytes.fromhex(h))[0] for h in m.group(1).split()]
    return L


def load_dump(p):
    d = open(p, 'rb').read(); o = 0; B = []
    while o < len(d):
        va, ln, fl = struct.unpack('<QQQ', d[o:o + 24]); o += 24; B.append((va, d[o:o + ln])); o += ln
    return B


def words(B, a, n):
    for va, x in B:
        if va <= a and a + 4 * n <= va + len(x): return list(struct.unpack('<%dI' % n, x[a - va:a - va + 4 * n]))
    return None


def prog(B, a):
    w = words(B, a, 64) or []; n = 0
    while n < len(w) and w[n]: n += 1
    return w[:n]


PDS_DATA = 0xda0001f000      # draw PDS data (colour DMA + DOUTU of the per-draw program)
PP_DOUTU = 0xda0001db80      # DOUTU data of the per-pixel program (all 46 captures)
PP_CODE = 0xda0001dc00       # PDS code/data area that holds the DOUTI words in the varying runs


def usc(x): return 0xe000000000 + (x << 2)


def load_b2(d):
    """{name: dict(perdraw=[words] or None, perpixel=[words], ao=int or None, dmadata=[...], douti=[...], pdu=[2 words])}"""
    R = {}
    for p in sorted(glob.glob(os.path.join(d, 'frag', 'b*.va.ta3d'))):
        B = load_dump(p); n = os.path.basename(p).split('.')[0]
        pd = words(B, PDS_DATA, 40); r = dict(perdraw=None, ao=None)
        for i in range(len(pd) - 4):
            if pd[i] == 0x375020 and pd[i + 1] == 0x80:      # DOUTD of the push-constant colour
                r['ao'] = (pd[i + 2] >> 13) & 0x1fff; r['nw'] = pd[i + 2] & 0xfff
                if 0x92000 <= pd[i + 4] < 0x93000: r['perdraw'] = prog(B, usc(pd[i + 4]))
        r['pdu'] = words(B, PP_DOUTU, 2); r['perpixel'] = prog(B, usc(r['pdu'][0]))
        r['pdscode'] = words(B, PP_CODE, 16)
        R[n[:3]] = r
    return R


def load_runs(d):
    M = {}
    for l in open(os.path.join(d, 'runs.txt')):
        m = re.search(r' frag (b\d\d)\S* \[colour=0x([0-9a-f]{8})', l)
        if not m: continue
        g = re.search(r'got 0x([0-9a-f]{8})', l)
        M[m.group(1)] = (int(m.group(2), 16), int(g.group(1), 16) if g else int(m.group(2), 16))
    return M


# ---------------------------------------------------------------- bit helpers
def groups(ws):
    g, c = [], []
    for w in ws:
        c.append(w)
        if w >> 31: g.append(c); c = []
    return g


def setf(ws, bits, v):
    ws = list(ws)
    for i, b in enumerate(bits):
        w, k = divmod(b, 32); ws[w] = ws[w] & ~(1 << k) | ((v >> i) & 1) << k
    return ws


def getf(ws, bits): return sum(((ws[b // 32] >> (b % 32)) & 1) << i for i, b in enumerate(bits) if b // 32 < len(ws))
def bit(ws, b): return getf(ws, (b,))


def diff(a, b):
    if len(a) != len(b): return 'length %d vs %d' % (len(a), len(b))
    return ','.join(str(32 * i + k) for i in range(len(a)) for k in range(32) if (a[i] ^ b[i]) >> k & 1) or '-'


S_FIELD = (14, 21, 25)       # convert form: source; float ALU form: third source C (addend / second add operand)
A_FIELD = (6, 12, 20)        # float ALU form: first source
B_FIELD = (22, 32, 38)       # float ALU form: second (multiplier) source
SLOT = {0: {5, 8, 18}, 1: {5, 8, 18}, 2: set(), 3: {23}}


def slot(g0, k):
    g = list(g0)
    for b in {5, 8, 18, 23}: g[0] &= ~(1 << b)
    for b in SLOT[k]: g[0] |= 1 << b
    if k & 1:
        if len(g) == 2: g = [g[0], g[1] & 0x7fffffff, 0x80000500]
        else: g[2] |= 1 << 8
    return g


# ---------------------------------------------------------------- expressions of every variant (for rounding)
def expr(n, c):
    """float results (before unorm) of variant n with inputs c (4 f32); computed in f32 (final-only rounding model)"""
    F = f32; r = lambda k: [c[(i + k) % 4] for i in range(4)]
    m = lambda a, b: F(a * b); ad = lambda a, b: F(a + b); fma = lambda a, b, d: F(a * b + d)
    k3 = F(0.3)
    T = {
        'f00': c, 'f01': [c[1], c[0], c[2], c[3]], 'f02': [c[2], c[1], c[0], c[3]], 'f03': [c[3], c[1], c[2], c[0]],
        'f04': [c[0]] * 4, 'f05': [c[3]] * 4, 'f06': c[:3] + [1.0], 'f08': [c[0], 0.0, 0.0, 1.0],
        'f09': [m(x, .5) for x in c], 'f10': [m(x, x) for x in c], 'f11': [ad(x, .125) for x in c],
        'b00': [m(c[i], r(1)[i]) for i in range(4)], 'b01': [m(c[i], c[3 - i]) for i in range(4)],
        'b02': [ad(c[i], r(1)[i]) for i in range(4)], 'b03': [ad(r(1)[i], -c[i]) for i in range(4)],
        'b04': [ad(1.0, -x) for x in c], 'b05': [ad(-x, .75) for x in c], 'b06': [m(x, .25) for x in c],
        'b07': [m(x, 2.0) for x in c], 'b08': [m(x, .75) for x in c], 'b09': [m(x, k3) for x in c],
        'b10': [ad(x, .5) for x in c], 'b11': [ad(x, k3) for x in c], 'b12': [m(c[0], .5), ad(c[1], .125), m(c[2], c[2]), c[3]],
        'b13': [fma(c[i], r(1)[i], r(2)[i]) for i in range(4)], 'b14': [fma(x, .5, .25) for x in c],
        'b15': [fma(x, x, .125) for x in c], 'b16': [min(c[i], r(1)[i]) for i in range(4)],
        'b17': [max(c[i], r(1)[i]) for i in range(4)], 'b18': [min(x, .5) for x in c], 'b19': [max(x, .5) for x in c],
        'b20': [fma(x, 2.0, -.5) for x in c], 'b21': [abs(ad(x, -.5)) for x in c],
        'b22': [fma(c[2], c[2], fma(c[0], c[0], m(c[1], c[1])))] * 4, 'b23': [m(x, .5) for x in c],
        'b24': c, 'b25': c, 'b26': c[::-1], 'b27': [m(x, x) for x in c], 'b28': [ad(x, .125) for x in c],
        'b29': [m(x, .5) for x in c], 'b30': [.5, .5, 0., 1.], 'b31': [.25, 1., 0., 1.], 'b32': c, 'b33': [.25, .25, 0., 1.],
    }
    return T.get(n)


B1_PIXEL = {'f00': 0xc3965a21, 'f01': 0xc396215a, 'f02': 0xc3215a96, 'f03': 0x21965ac3, 'f04': 0x21212121, 'f05': 0xc3c3c3c3,
            'f06': 0xff965a21, 'f08': 0xff000021, 'f09': 0x614b2d10, 'f10': 0x95582004, 'f11': 0xe3b67a41}   # GFX-NOTES; f07 is CPU-packed


def rounding(M):
    print('== 1. rounding: every measured pixel byte (f07 left out: the driver packs it on the CPU)')
    allm = {k: (0xc3965a21, v) for k, v in B1_PIXEL.items()}; allm.update(M)
    for name, fn in (('f16 (RNE) then x255 nearest', unorm8), ('f32 x255 halves down (batch-1 model)', unorm8_f32_halfdown)):
        ok = tot = 0; miss = []
        for n, (col, got) in sorted(allm.items()):
            v = expr(n, chans(col))
            for i, x in enumerate(v):
                tot += 1; e = fn(x); g = (got >> 8 * i) & 255
                if e == g: ok += 1
                else: miss.append('%s.%s %02x/%02x' % (n, 'RGBA'[i], e, g))
        print('  %-38s %d of %d right; misses (model/measured): %s' % (name, ok, tot, ' '.join(miss) or 'none'))
    if 'b23' in M: print('  b23 (pre-registered discriminator): measured %08x, f16 model %08x' % (M['b23'][1], word([unorm8(x) for x in expr('b23', chans(M['b23'][0]))])))


# ---------------------------------------------------------------- batch 1 tests (unchanged)
def batch1(L):
    tot = ok = 0
    base = groups(L['f00_base'])
    for name, src in (('f01_yxzw', (2, 1, 3, 4)), ('f02_zyxw', (3, 2, 1, 4)), ('f03_wyzx', (4, 2, 3, 1))):
        pred = [w for k, g in enumerate(base[:4]) for w in setf(g, S_FIELD, src[k])] + [w for g in base[4:] for w in g]
        r = pred == L[name]; tot += 1; ok += r
        print('%-9s whole program from f00 + S: %s' % (name, 'RIGHT' if r else 'WRONG ' + diff(pred, L[name])))
    for name in ('f09_half', 'f10_sq', 'f11_add'):
        g = groups(L[name]); a = [getf(x, A_FIELD) for x in g[:4]]
        print('%-9s A field (6,12,20) per group: %s' % (name, a))
        for k in (1, 2, 3):
            p = setf(slot(g[0], k), A_FIELD, k + 1)
            d = diff(p, g[k]); r = d == '-'
            if name != 'f09_half': tot += 1; ok += r
            print('   G%d from G0: %s%s' % (k, 'RIGHT' if r else 'differs in bits ' + d, '  (training)' if name == 'f09_half' else ''))
        print('   G4+end identical to f00: %s' % (g[4:] == base[4:]))
    print('batch 1 held-out groups/programs right: %d of %d' % (ok, tot))


# ---------------------------------------------------------------- float ALU group decode (batch 2)
# constant index (fit, ISA-FRAG-NOTES 4.3): B slot = B + 8*bit50, C slot = C + 8*bit37
def decode(g):
    A, B, C = getf(g, A_FIELD), getf(g, B_FIELD) + 8 * bit(g, 50), getf(g, S_FIELD) + 8 * bit(g, 37)
    if bit(g, 13) and bit(g, 17): op = 'max' if bit(g, 48) else 'min'
    elif bit(g, 13): op = 'add'
    elif bit(g, 7): op = 'mul'
    else: op = 'fma'
    return dict(op=op, A=A, B=B, C=C, nA=bit(g, 47), nC=bit(g, 52))


KTAB_DERIVE = {'f09': 0.5, 'b06': 0.25, 'b07': 2.0, 'b08': 0.75, 'b09': 0.3, 'b04': 1.0, 'f11': 0.125}
# per variant: {group index: (op, sources...)}; sources 'x'..'w' = colour channel, float = constant, 'T' = temp, '-' prefix = negated
R1 = lambda k: 'xyzw'[(k + 1) % 4]
R2 = lambda k: 'xyzw'[(k + 2) % 4]
SPEC = {
    'f09': {k: ('mul', 'xyzw'[k], 0.5) for k in range(4)}, 'f10': {k: ('mul', 'xyzw'[k], 'xyzw'[k]) for k in range(4)},
    'f11': {k: ('add', 'xyzw'[k], 0.125) for k in range(4)},
    'b00': {k: ('mul', 'xyzw'[k], R1(k)) for k in range(4)}, 'b01': {0: ('mul', 'x', 'w'), 1: ('mul', 'y', 'z')},
    'b02': {k: ('add', 'xyzw'[k], R1(k)) for k in range(4)}, 'b03': {k: ('add', R1(k), '-' + 'xyzw'[k]) for k in range(4)},
    'b04': {k: ('add', 1.0, '-' + 'xyzw'[k]) for k in range(4)}, 'b05': {k: ('add', '-' + 'xyzw'[k], 0.75) for k in range(4)},
    'b06': {k: ('mul', 'xyzw'[k], 0.25) for k in range(4)}, 'b07': {k: ('mul', 'xyzw'[k], 2.0) for k in range(4)},
    'b08': {k: ('mul', 'xyzw'[k], 0.75) for k in range(4)}, 'b09': {k: ('mul', 'xyzw'[k], 0.3) for k in range(4)},
    'b10': {k: ('add', 'xyzw'[k], 0.5) for k in range(4)}, 'b11': {k: ('add', 'xyzw'[k], 0.3) for k in range(4)},
    'b12': {0: ('mul', 'x', 0.5), 1: ('add', 'y', 0.125), 2: ('mul', 'z', 'z')},
    'b13': {k: ('fma', 'xyzw'[k], R1(k), R2(k)) for k in range(4)}, 'b14': {k: ('fma', 'xyzw'[k], 0.5, 0.25) for k in range(4)},
    'b15': {k: ('fma', 'xyzw'[k], 'xyzw'[k], 0.125) for k in range(4)},
    'b16': {k: ('min', 'xyzw'[k], R1(k)) for k in range(4)}, 'b17': {k: ('max', 'xyzw'[k], R1(k)) for k in range(4)},
    'b18': {k: ('min', 'xyzw'[k], 0.5) for k in range(4)}, 'b19': {k: ('max', 'xyzw'[k], 0.5) for k in range(4)},
    'b20': {k: ('fma', 'xyzw'[k], 2.0, -0.5) for k in range(4)}, 'b21': {2 * k: ('add', 'xyzw'[k], -0.5) for k in range(4)},
    'b22': {0: ('mul', 'y', 'y'), 1: ('fma', 'x', 'x', 'T'), 2: ('fma', 'z', 'z', 'T')},
    'b23': {k: ('mul', 'xyzw'[k], 0.5) for k in range(4)},
}
DERIVE = ('f09', 'f10', 'f11', 'b02', 'b03', 'b13', 'b16', 'b17') + tuple(KTAB_DERIVE)


def fields(B2, L):
    progs = {n[:3]: L[n] for n in L if n[:3] in ('f09', 'f10', 'f11')}
    ao = {n: 1 for n in progs}
    for n, r in B2.items():
        if r['perdraw']: progs[n] = r['perdraw']; ao[n] = r['ao']
    # constant table from the derive captures (mul: B slot, add: C slot)
    ktab = {}
    for n, k in KTAB_DERIVE.items():
        g = groups(progs[n])[0]; d = decode(g)
        ktab[k] = d['B'] if d['op'] == 'mul' else d['C']
    print('== 3. float ALU groups: A=(6,12,20) B=(22,32,38)+8*b50 C=(14,21,25)+8*b37, op bits 7/13/17/48, neg 47 (A) / 52 (C)')
    print('  constant index table from %s: %s' % (','.join(KTAB_DERIVE), ', '.join('%g->%d' % kv for kv in sorted(ktab.items(), key=lambda t: t[1]))))

    def enc(s, base):
        neg = isinstance(s, str) and s.startswith('-') or (not isinstance(s, str) and s < 0)
        if isinstance(s, str):
            s = s.lstrip('-'); return (0 if s == 'T' else base + 'xyzw'.index(s)), neg
        return ktab.get(abs(s), -1), neg

    score = {'derive': [0, 0], 'check': [0, 0]}
    for n in sorted(SPEC):
        if n not in progs: continue
        G = groups(progs[n]); res = []
        for gi, sp in SPEC[n].items():
            d = decode(G[gi]); op = sp[0]; src = [enc(s, ao[n]) for s in sp[1:]]
            if op == 'mul': ok = sorted([d['A'], d['B']]) == sorted(s for s, _ in src) and not d['nA'] and not d['nC']
            elif op in ('add', 'min', 'max'):
                ok = sorted([(d['A'], d['nA']), (d['C'], d['nC'])]) == sorted(src)
            else:
                ok = sorted([d['A'], d['B']]) == sorted(s for s, _ in src[:2]) and (d['C'], d['nC']) == src[2]
            ok = ok and d['op'] == op
            res.append('G%d %s' % (gi, 'ok' if ok else 'NO(%s A%d B%d C%d nA%d nC%d)' % (d['op'], d['A'], d['B'], d['C'], d['nA'], d['nC'])))
            s = score['derive' if n in DERIVE else 'check']; s[0] += ok; s[1] += 1
        print('  %s %-6s ao=%d: %s' % (n, 'derive' if n in DERIVE else 'CHECK', ao[n], ', '.join(res)))
    print('  groups right: derive %d of %d, check %d of %d' % tuple(score['derive'] + score['check']))
    return progs, ao


def preregistered(B2, L, progs, ao):
    print('== 2. predictions written before batch 2')
    # B field: b00 / b01 (sources from the DOUTD ao, not a fixed 1-4)
    ok = tot = 0
    for n, want in (('b00', [(0, 1), (1, 2), (2, 3), (3, 0)]), ('b01', [(0, 3), (1, 2)])):
        G = groups(progs[n])
        for gi, (a, b) in enumerate(want):
            got = sorted([getf(G[gi], A_FIELD), getf(G[gi], B_FIELD)]); exp = sorted([ao[n] + a, ao[n] + b])
            tot += 1; ok += got == exp
    print('  B field 22/32/38 (fmul reg*reg): %d of %d groups (b00 4, b01 2 ALU groups; ao=%d)' % (ok, tot, ao['b00']))
    # bits 7 / 13
    cnt = {'mul': [0, 0], 'add': [0, 0], 'fma': [0, 0]}
    for n in sorted(SPEC):
        if n not in progs: continue
        G = groups(progs[n])
        for gi, sp in SPEC[n].items():
            op = {'min': 'add', 'max': 'add'}.get(sp[0], sp[0]); g = G[gi]
            want = {'mul': (1, 0), 'add': (0, 1), 'fma': (0, 0)}[op]
            cnt[op][1] += 1; cnt[op][0] += (bit(g, 7), bit(g, 13)) == want
    print('  bit 7 = mul, 13 = add (fma: neither; min/max counted as add): ' + ', '.join('%s %d of %d' % (k, v[0], v[1]) for k, v in cnt.items()))
    # b12 = f09 G0 + f11 G1 + f10 G2 + f00 G3 (the 'one program, four forms' variant)
    f = {k: groups(L[k]) for k in ('f00_base', 'f09_half', 'f10_sq', 'f11_add')}
    pred = f['f09_half'][0] + f['f11_add'][1] + f['f10_sq'][2] + f['f00_base'][3] + [w for g in f['f00_base'][4:] for w in g]
    print('  b12 from f09 G0 + f11 G1 + f10 G2 + f00 G3 + f00 G4/end: %s' % ('RIGHT (15 of 15 words)' if pred == progs['b12'] else 'differs ' + diff(pred, progs['b12'])))
    # 0.3: PDS colour DMA and constant memory unchanged, no f32 0.3 word in the code
    same = all(B2[n]['ao'] == 1 and B2[n]['nw'] == 4 for n in ('b07', 'b09', 'b11'))
    lit = any(0x3e99999a in progs[n] or 0x3e99999b in progs[n] for n in ('b09', 'b11'))
    print('  0.3: PDS colour DMA = f09 (ao 1, 4 words): %s; 0.3 as an f32 word in the code: %s; b09 vs b07 (x2.0) differ in bits: %s (bit 50 of each group)'
          % (same, lit, diff(progs['b07'], progs['b09'])))


def perpixel(B2):
    print('== 4. per-pixel program (DOUTU data at 0xda0001db80) and DOUTI words (Mesa pdsc_douti_src0 layout)')
    for n, r in sorted(B2.items()):
        pp = r['perpixel']; tail = ' '.join('%08x' % w for w in pp[-3:])
        s = getf(pp[:2], S_FIELD) if len(pp) == 5 else None
        line = '  %s DOUTU %05x/%x per-draw prog %s  per-pixel %2d words, tail %s' % (
            n, r['pdu'][0], r['pdu'][1], ('%d words' % len(r['perdraw'])) if r['perdraw'] else 'none   ', len(pp), tail)
        if s is not None: line += '  (BG-shaped, reads S=%d)' % s
        print(line)
        pc = r['pdscode']
        if pc[0] and pc[0] >> 28 != 0xf:
            i = 0; out = []
            while i + 1 < len(pc) and pc[i] >> 28 != 0xf and (pc[i] or pc[i + 1]):
                lo, hi = pc[i], pc[i + 1]; v = hi << 32 | lo
                out.append('dest %d off %d size %dD shade %d persp %d%s' % ((v >> 54) & 0xff, (v >> 8) & 0xff, ((v >> 18) & 3) + 1,
                           (v >> 24) & 3, (v >> 16) & 1, ' last' if v >> 63 else ''))
                i += 2
            if out: print('      DOUTI: ' + '; '.join(out))


def main():
    L = load_an(sys.argv[1])
    batch1(L)
    if len(sys.argv) < 3: return
    B2 = load_b2(sys.argv[2]); M = load_runs(sys.argv[2])
    rounding(M)
    progs, ao = fields(B2, L)
    preregistered(B2, L, progs, ao)
    perpixel(B2)


if __name__ == '__main__':
    main()
