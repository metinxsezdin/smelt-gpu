#!/usr/bin/env python3
"""Offline field tests on the captured fragment programs (vendor bytes are read from the capture dir, not stored here).

usage: frag_fields.py FRAGCAP_DIR      (the folder with an.txt written by fragcap/an.py)

Train/test split (fixed before looking at the test programs' bytes in detail):
  train  f00 (slot model, S field 14/21/25)  and  f09 (A field of the float ALU form: bits 6, 12, 20)
  test   f10, f11: G1-G3 predicted from G0 of the same program + slot model + A field.
         f01-f03: whole programs predicted from f00 + S field (the earlier test, repeated).
  rounding: x*255 rounded to f32, halves rounded down, against f00, f09, f10, f11 pixel words.
"""
import re, struct, sys

def load(d):
    L = {}
    for line in open(d + '/an.txt'):
        if line.startswith('=='): cur = line.split()[1].split('.')[0]
        m = re.match(r'\s+\[\d+\] e000249680 len \d+: (.*)', line)
        if m: L[cur] = [struct.unpack('<I', bytes.fromhex(h))[0] for h in m.group(1).split()]
    return L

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

def getf(ws, bits): return sum(((ws[b // 32] >> (b % 32)) & 1) << i for i, b in enumerate(bits))

S_FIELD = (14, 21, 25)       # conversion form (f00): source shared register 1-4
A_FIELD = (6, 12, 20)        # float ALU form (f09): first source shared register 1-4
SLOT = {0: {5, 8, 18}, 1: {5, 8, 18}, 2: set(), 3: {23}}   # word-0 bits per output byte (from f00)

def slot(g0, k):
    """group for output byte k from the byte-0 group: slot bits, and odd bytes get word 2 bit 72 (2-word groups get 0x80000500)."""
    g = list(g0)
    for b in {5, 8, 18, 23}: g[0] &= ~(1 << b)
    for b in SLOT[k]: g[0] |= 1 << b
    if k & 1:
        if len(g) == 2: g = [g[0], g[1] & 0x7fffffff, 0x80000500]
        else: g[2] |= 1 << 8
    return g

def diff(a, b):
    if len(a) != len(b): return 'length %d vs %d' % (len(a), len(b))
    return ','.join(str(32 * i + k) for i in range(len(a)) for k in range(32) if (a[i] ^ b[i]) >> k & 1) or '-'

def main():
    L = load(sys.argv[1]); tot = ok = 0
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
        rest = g[4:] == base[4:]
        print('   G4+end identical to f00: %s' % rest)
    print('held-out groups/programs right: %d of %d' % (ok, tot))
    # rounding
    f = lambda x: struct.unpack('<f', struct.pack('<f', x))[0]
    import math
    C = (0x21, 0x5a, 0x96, 0xc3); meas = {'f00': 0xc3965a21, 'f09': 0x614b2d10, 'f10': 0x95582004, 'f11': 0xe3b67a41}
    ops = {'f00': lambda c: c, 'f09': lambda c: f(c * 0.5), 'f10': lambda c: f(c * c), 'f11': lambda c: f(c + 0.125)}
    for rn, r in (('half-down', lambda y: math.ceil(y - 0.5)), ('half-even', round), ('half-up', lambda y: math.floor(y + 0.5))):
        res = []
        for k, op in ops.items():
            w = sum(max(0, min(255, r(f(min(1.0, op(f(x / 255))) * 255)))) << 8 * i for i, x in enumerate(C))
            res.append('%s %s' % (k, 'ok' if w == meas[k] else '%08x' % w))
        print('rounding f32(x*255) then %-9s: %s' % (rn, ', '.join(res)))

main()
