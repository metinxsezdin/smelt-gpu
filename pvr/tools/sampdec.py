#!/usr/bin/env python3
"""Sample-group (`..3e`) and tile-write / blend (`..aa`) field rules, checked against capture dumps (TEXTURE-NOTES 13).

usage: sampdec.py CAPDIR [CAPDIR...]       e.g. sampdec.py SP/cap4 SP/cap6 SP/cap9
  For each run CAPDIR/out/<name>.va.ta3d: per-pixel program 0xe000249600 (pp) and per-draw program 0xe000249680 (pd),
  split into groups (bit 31 of a word ends a group). Prints every sample and tile-write group with the run's context
  (fragment PDS DOUTD of the descriptor pair and of the constants), then checks the rules below and reports fit /
  HELD / BLIND runs apart (marks from CAPDIR/plan.txt; BLIND words from CAPDIR/blind.json, scored once).
Program words are vendor data: this tool prints them to the terminal only.

Rules (label: [meas] seen in every capture, [fit] fitted on the listed points; anything else is printed, not decoded):
  S0 [meas] sample group = word 0 low byte 0x3e (0xbe once, i06); 1, 2 or 3 words.
  S1 [meas] 3-word form iff textureOffset; word 3 = 800c8100 for every offset seen (the offset value is not in it).
  S2 [fit 2/2] word 1 bit 15 set on the second sample group of a program, clear on the first.
  S3 [meas constant] word 1 bits 0-3 = 8, bits 16-30 = 0x4240 (c24.... / 424....).
  S4 [fit] word 1 bits 4-11 do NOT depend on the sampler state (filter, address, bias, LOD, aniso: 0 changes in cap6);
     they change only with the shader's coordinate / register layout (s01 magl changed the constant 0.375->0.5, p01/p04
     too). Values are listed, not decoded.
  B0 [meas] tile-write group = word 0 low byte 0xaa.
  B1 [fit 8/8] 2 words iff the alpha factors differ from the colour factors.
  B2 [fit 8/8] word 0 bits 9 and 14 set iff no blending and write mask 0xf (no destination read).
  B3 [fit 2 points] dst factor ONE vs ONE_MINUS_SRC_ALPHA (src ONE, same alpha) = word 0 bits 29-30 (94b2 vs f4b2).
"""
import json, os, re, struct, sys


def load(p):
    d = open(p, 'rb').read(); o = 0; B = {}
    while o + 24 <= len(d):
        a, ln, fl = struct.unpack('<QQQ', d[o:o + 24]); o += 24; B[a] = d[o:o + ln]; o += ln
    return B


def rd(B, a, n):
    for b, x in B.items():
        if b <= a < b + len(x):
            m = min(n, (len(x) - (a - b)) // 4); return list(struct.unpack('<%dI' % m, x[a - b:a - b + 4 * m]))
    return []


def groups(ws):
    g, c, out = [], [], []
    for i, w in enumerate(ws):
        if w == 0 and all(x == 0 for x in ws[i:i + 3]): break
        c.append(w)
        if w >> 31: out.append(tuple(c)); c = []
    return out


def pds_ctx(B):
    """DOUTD pairs whose source is the descriptor page (0x8000020c00..) and the preceding constants DMA."""
    r = {}
    for b, x in B.items():
        n = len(x) // 4; W = struct.unpack('<%dI' % n, x[:n * 4])
        for i in range(2, n - 2, 2):
            va = W[i] | (W[i + 1] & 0xff) << 32
            if 0x8000020c00 <= va < 0x8000020c40 and not r:
                s1 = W[i - 2]; d1 = W[i - 1]
                r = dict(desc_off=va - 0x8000020c00, desc_ao=d1 >> 13 & 0x1fff, desc_n=d1 & 0xfff,
                         const_ao=s1 >> 13 & 0x1fff, const_n=s1 & 0xfff)
    return r


H = lambda g: ' '.join('%08x' % w for w in g)


def marks(cap):
    m = {}
    p = os.path.join(cap, 'plan.txt')
    if os.path.exists(p):
        for l in open(p):
            t = l.split()
            if len(t) >= 3 and re.match(r'^[a-z]+\d', t[0]) and not l.startswith(' '):
                m[t[0]] = 'BLIND' if 'BLIND' in t[2:4] else 'HELD' if 'HELD' in t[2:4] else 'fit'
    return m


def main():
    caps = sys.argv[1:]
    if not caps: print(__doc__); return 1
    cnt = {}; blind_score = []
    def tally(kind, mark, ok):
        k = (kind, mark); a = cnt.setdefault(k, [0, 0]); a[0] += ok; a[1] += 1
    for cap in caps:
        out = os.path.join(cap, 'out'); mk = marks(cap)
        bj = os.path.join(cap, 'blind.json'); blind = json.load(open(bj)) if os.path.exists(bj) else {}
        if not os.path.isdir(out): print('%s: no out/ (not run)' % cap); continue
        for f in sorted(os.listdir(out)):
            if not f.endswith('.va.ta3d'): continue
            nm = f[:-8]; B = load(os.path.join(out, f)); mark = mk.get(nm, 'fit')
            pp = groups(rd(B, 0xe000249600, 32)); pd = groups(rd(B, 0xe000249680, 40)); ctx = pds_ctx(B)
            for where, prog in (('pp', pp), ('pd', pd)):
                smp = [g for g in prog if g[0] & 0x7f == 0x3e]
                for k, g in enumerate(smp):
                    print('%-6s %-14s %s S %-28s ctx %s' % (os.path.basename(cap), nm, where, H(g), ctx))
                    if len(g) >= 2:
                        w1 = g[1]
                        tally('S2 second-sample bit15', mark, (w1 >> 15 & 1) == (k == 1 and len(smp) == 2))
                        tally('S3 constant bits', mark, (w1 & 0xf) == 8 and (w1 >> 16 & 0x7fff) == 0x4240)
                        tally('S1 3-word iff w1 bit31 clear', mark, (len(g) == 3) == (not w1 >> 31))
                        if len(g) == 3: tally('S1 word3 800c8100', mark, g[2] == 0x800c8100)
                for g in prog:
                    if g[0] & 0xff == 0xaa: print('%-6s %-14s %s B %s' % (os.path.basename(cap), nm, where, H(g)))
            if nm in blind:
                txt = {'pd': ' '.join(H(g) for g in pd if g[0] & 0x7f == 0x3e), 'pp': H([w for g in pp for w in g]),
                       'pd_all': H([w for g in pd for w in g])}
                for key, want in blind[nm].items():
                    for w in want:
                        if key == 'pd': ok = w == txt['pd']
                        elif key == 'pd_word3': ok = any(len(g) == 3 and '%08x' % g[2] == w for g in pd if g[0] & 0x7f == 0x3e)
                        else: ok = w in txt['pp'] or w in txt['pd_all']
                        blind_score.append((nm, key, w, ok))
    print('\nrule checks (ok/total) by run mark:')
    for (k, m), (a, n) in sorted(cnt.items()): print('  %-32s %-5s %d/%d' % (k, m, a, n))
    if blind_score:
        print('\nBLIND (frozen in blind.json): %d/%d right' % (sum(x[3] for x in blind_score), len(blind_score)))
        for x in blind_score: print('  %-12s %-8s %-22s %s' % (x[0], x[1], x[2], 'right' if x[3] else 'WRONG'))
    return 0


if __name__ == '__main__':
    sys.exit(main())
