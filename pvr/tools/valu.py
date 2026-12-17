#!/usr/bin/env python3
"""Vertex ALU temps, varying iteration and the #4 fragment: rules from batch cap7 (pvr/TARGET4-NOTES.md).

  valu.py dump DIR...                    vertex program groups (+ decode) and fragment per-pixel program of every capture
  valu.py abank CAP7                     A-slot source rules S1/K1 on hand-labelled cap7 groups (TARGET4-NOTES section 6)
  valu.py check CAP7 [OLD_DIR...]        score the rules: fit runs and held-out runs (spec.json `held`) of cap7 apart,
                                         OLD_DIR (cap3/vert, cap4/out, cap5/out, cap2/frag) = captures made before the
                                         rules, i.e. held out. Prints counts only. Exit 1 if a rule misses.
Reads vendor dumps (*.va.ta3d) from the scratchpad; nothing vendor-made is stored here.

Rules (bit n of a group = bit n%32 of word n/32):
  T1 [fit cap7]   a vertex float ALU group with bit 41 = t writes temp t; an output group (low 7 bits 0x3a) whose
                  bits 16-17 = t + 1 reads the temp written by the closest ALU group before it (so: bits 16-17 of the
                  output group = 1 + bit 41 of the last ALU group before it).
  T2 [fit cap7]   word 1 bit 4 (= bit 36) of a vertex ALU group = its C operand is an earlier ALU result (chain
                  ALU -> ALU). Checked on T-family runs against the GLSL (the C operand of each group, labelled below).
  I1 [fit]        per-pixel program start (iteration) word, ALU form `a0..1a.c` / move form `20..188c a1000090`:
                  bit 16 = perspective-correct iteration (smooth), 0 for noperspective; bit 7 = f16 (mediump) iteration
                  in the ALU form (packed f16 ALU groups follow, DOUTU temps halve).
  I2 [fit]        fragment ALU group reading a varying: B field (bits 22, 32, 38) = iterated component register
                  (0..3 for one vec4), A field (6, 12, 20) = the uniform (shared register, DMA'd component) or constant.
  D1 [fit]        move-form varying: DOUTI pair `030c0202 80000000` (dest 0, 4D, perspective bit 16 = 0, no W issue)
                  for noperspective; `03000000 00000000` (W) + `030d0202 80400000` (perspective 1) for smooth.
  S1 [fit cap7]   A field (6, 12, 20) of a vertex float group whose A operand is a shared register (a DMA'd literal)
                  = that register number (k08 -> k30: -1.5 moves S2 -> S6 and only bit 20 of G1 changes).
  K1 [fit cap7]   A operand from the constant table: index = A field + 8 x bit 29; the fragment indices hold for
                  0.75 (13), 0.25 (6), 0.5 (2), 2.0 (0). 3.0 -> 11, -1.0 -> 10, 1.5 -> 1 (with bit 19) are single
                  observations; what tells 1.5 (1) from the fragment's 1.0 (1) is not decoded.
"""
import glob, json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from vtx import load_va, rd, usc_groups, PDS, USC, STREAM  # noqa: E402
import frag_fields as FF  # noqa: E402


def g(ws, bits): return sum(((ws[b // 32] >> (b % 32)) & 1) << i for i, b in enumerate(bits) if b // 32 < len(ws))


def is_out(ws): return len(ws) == 1 and ws[0] & 0x7f == 0x3a


def vprog(p):
    B = load_va(p); s = rd(B, STREAM, 40); i = s.index(0x10001da8)
    d = rd(B, PDS + s[i + 2], 24); code = rd(B, PDS + ((s[i] & 0xfffffff) << 4), 4)
    for w in code:
        if w >> 28 == 0xf and w & 7 == 2: return [x for x in usc_groups(B, USC + (d[2 * ((w >> 3) & 0x7f) - 4] << 2))]
    return []


def fprog(p):
    B = FF.load_dump(p); pdu = FF.words(B, FF.PP_DOUTU, 2)
    pp = FF.prog(B, FF.usc(pdu[0])) if pdu else []
    return dict(doutu=pdu, pp=pp, douti=FF.words(B, FF.PP_CODE, 8) or [])


def name(p): return os.path.basename(p).split('.')[0]


def caps(d): return sorted(glob.glob(os.path.join(d, '*.va.ta3d')))


def t1(groups):
    """-> list of (ok, text) for every output group that reads a temp."""
    r, last = [], None
    for ws in groups:
        if is_out(ws):
            t = ws[0] >> 16 & 3
            if t: r.append((last is not None and len(last) > 1 and (last[1] >> 9 & 1) == t - 1, ws[0], tuple(last or ())))
        elif ws != [0x8000031c]: last = ws
    return r


# T2 labels: per cap7 T-family run, for each ALU group in program order, 1 if its C operand is an earlier ALU result.
# Written from the GLSL and the group order (sources read with the ISA-FRAG A/B/C map), not from bit 36.
T2_LABEL = {'k01_c2': [0, 1], 'k02_c2y': [0, 1], 'k03_c4': [0, 1, 1], 'k04_fma': [0, 1, 1], 'k05_tab': [0, 1, 1],
            'k06_dot4': [0, 1, 0, 1], 'k07_dot3': [0, 1, 0, 1], 'k10_prec': [0, 1, 1], 'k11_neg': [0, 1, 1],
            'k08_mat': [0, 1, 0, 1, 0, 1, 0, 1], 'k09_matT': [0, 1, 0, 1, 0, 1, 0, 1],
            'k12_cse': [0, 0, 1, 1, 1, 0, 0], 'k13_ind': [0, 1, 1, 0, 1, 1, 0, 0]}


# A-slot labels: (run, ALU group index) -> ('S', register) or ('K', value). Written from the GLSL, the shared-literal
# DMA map (vtxout.capture) and the group order; not from the A field.
A_LABEL = {('k03_c4', 2): ('S', 2), ('k04_fma', 2): ('S', 2), ('k10_prec', 2): ('S', 2), ('k13_ind', 1): ('S', 2),
           ('k13_ind', 4): ('S', 3), ('k08_mat', 1): ('S', 2), ('k08_mat', 5): ('S', 3), ('k30_t4', 1): ('S', 6),
           ('k30_t4', 5): ('S', 2), ('k31_t4a', 1): ('S', 2), ('k31_t4a', 5): ('S', 3),
           ('k08_mat', 4): ('K', 0.25), ('k08_mat', 6): ('K', 0.5), ('k08_mat', 7): ('K', 0.75), ('k05_tab', 0): ('K', 2.0),
           ('k30_t4', 4): ('K', 0.25), ('k30_t4', 6): ('K', 0.5), ('k30_t4', 7): ('K', 0.75)}
FRAG_TABLE = {2.0: 0, 1.0: 1, 0.5: 2, 0.25: 6, 0.3: 8, 0.125: 9, 0.75: 13}


def abank(a):
    sc = {'S1': [0, 0], 'K1': [0, 0]}
    for (n, i), (k, v) in sorted(A_LABEL.items()):
        alu = [ws for ws in vprog(os.path.join(a[0], 'out', n + '.va.ta3d')) if not is_out(ws) and ws != [0x8000031c]]
        ws = alu[i]; A = g(ws, (6, 12, 20))
        if k == 'S': ok = A == v; r = 'S1'
        else: ok = A + 8 * (ws[0] >> 29 & 1) == FRAG_TABLE[v]; r = 'K1'
        sc[r][0] += ok; sc[r][1] += 1
        if not ok: print('MISS', r, n, i, k, v, ' '.join('%08x' % w for w in ws))
    for r, (o, t) in sc.items(): print('%s %s fit %d of %d' % (r, 'A = shared register     ' if r == 'S1' else 'A + 8*b29 = frag index  ', o, t))
    return 0 if all(o == t for o, t in sc.values()) else 1


def check(a):
    cap = a[0]; spec = json.load(open(os.path.join(cap, 'spec.json'))); held = {n for n, v in spec.items() if v['held']}
    bad = 0
    # ---- T1
    sc = {'fit': [0, 0], 'held': [0, 0], 'old': [0, 0]}; seen = set()
    for p in caps(os.path.join(cap, 'out')):
        n = name(p); k = 'held' if n in held else 'fit'
        for ok, *_ in t1(vprog(p)): sc[k][0] += ok; sc[k][1] += 1
    for d in a[1:]:
        for p in caps(d):
            try: gr = vprog(p)
            except (ValueError, TypeError): continue
            for ok, w, last in t1(gr):
                if (w, last) in seen: continue                      # count distinct (output, producer) pairs only
                seen.add((w, last)); sc['old'][0] += ok; sc['old'][1] += 1
    for k, (o, t) in sc.items(): print('T1 temp dst bit 41 / output bits 16-17  %-5s %d of %d' % (k, o, t)); bad += o != t
    # ---- T2
    sc = {'fit': [0, 0], 'held': [0, 0]}
    for n, lab in T2_LABEL.items():
        alu = [ws for ws in vprog(os.path.join(cap, 'out', n + '.va.ta3d')) if not is_out(ws) and ws != [0x8000031c]]
        if len(alu) != len(lab): print('T2 %s: %d groups, %d labels' % (n, len(alu), len(lab))); bad += 1; continue
        k = 'held' if n in held else 'fit'
        for ws, l in zip(alu, lab): sc[k][0] += (len(ws) > 1 and ws[1] >> 4 & 1) == l; sc[k][1] += 1
    for k, (o, t) in sc.items(): print('T2 bit 36 = C is an ALU result         %-5s %d of %d' % (k, o, t)); bad += o != t
    # ---- I1 / D1 / I2 on the fragment side (F, P, V families) and the old varying captures
    persp = lambda n, s: 0 if 'noperspective' in s['frag'] else 1
    sc = {'fit': [0, 0], 'held': [0, 0], 'old': [0, 0]}; d1 = {'fit': [0, 0], 'held': [0, 0]}; i2 = {'fit': [0, 0], 'held': [0, 0]}
    for n, s in spec.items():
        if s['fam'] == 'T' or 'flat' in s['frag']: continue
        f = fprog(os.path.join(cap, 'out', n + '.va.ta3d')); w0 = f['pp'][0]; k = 'held' if n in held else 'fit'
        f16 = 'mediump' in s['frag'] and '*' in s['frag']
        ok = (w0 >> 16 & 1) == persp(n, s) and (w0 >> 30 != 2 or (w0 >> 7 & 1) == f16)
        sc[k][0] += ok; sc[k][1] += 1
        if w0 >> 28 == 2:                                           # move form: DOUTI in PDS code
            want = [0x030c0202, 0x80000000] if not persp(n, s) else [0x03000000, 0, 0x030d0202, 0x80400000]
            d1[k][0] += f['douti'][:len(want)] == want; d1[k][1] += 1
        elif not f16 and 'p.c' in s['frag'] and s['frag'].count('*') == 1:   # one f32 multiply by a uniform
            gs = FF.groups(f['pp'][1:]); gs = gs[:4]
            i2[k][0] += [g(x, (22, 32, 38)) for x in gs] == [0, 1, 2, 3] and len({g(x, (6, 12, 20)) for x in gs}) == 1; i2[k][1] += 1
    for d in a[1:]:
        for p in sorted(glob.glob(os.path.join(d, 'b2[4-9]*.va.ta3d'))):   # cap2 varying captures (smooth, ISA-FRAG 5)
            w0 = fprog(p)['pp'][0]
            if 'flat' in p: continue
            sc['old'][0] += (w0 >> 16 & 1) == 1; sc['old'][1] += 1
    for k, (o, t) in sc.items(): print('I1 start word bit 16 persp, bit 7 f16  %-5s %d of %d' % (k, o, t)); bad += o != t
    for k, (o, t) in d1.items(): print('D1 DOUTI noperspective / smooth         %-5s %d of %d' % (k, o, t)); bad += o != t
    for k, (o, t) in i2.items(): print('I2 B = varying comp, A = one uniform    %-5s %d of %d' % (k, o, t)); bad += o != t
    return 1 if bad else 0


def dump(a):
    for d in a:
        for p in caps(d):
            try: print(name(p), 'V:', ' | '.join(' '.join('%08x' % w for w in ws) for ws in vprog(p)))
            except (ValueError, TypeError): pass
            f = fprog(p)
            if f['pp']: print('   F: DOUTU %s PP %s DOUTI %s' % (' '.join('%x' % x for x in f['doutu']), ' '.join('%08x' % w for w in f['pp']),
                                                              ' '.join('%08x' % w for w in f['douti'])))


if __name__ == '__main__':
    a = sys.argv[1:]
    if not a or a[0] not in ('dump', 'check', 'abank'): print(__doc__); sys.exit(2)
    sys.exit({'check': check, 'abank': abank, 'dump': lambda x: dump(x) or 0}[a[0]](a[1:]))
