#!/usr/bin/env python3
"""Vertex ALU temps, varying iteration and the #4 fragment: rules from batch cap7 (pvr/TARGET4-NOTES.md).

  valu.py dump DIR...                    vertex program groups (+ decode) and fragment per-pixel program of every capture
  valu.py abank CAP7                     A-slot source rules S1/K1 on hand-labelled cap7 groups (TARGET4-NOTES section 6)
  valu.py cap8 CAP8 [--blind]            batch-8 rules M1 F1 K1 H1 P1 (section 7 of TARGET4-NOTES); --blind scores the
                                         frozen predictions on CAP8/blind once (rules fixed in this file beforehand)
  valu.py sec9 CAP15 CAP18 VS54 CAP22         P1 walk (column-major), fetch registers V1/V1' (TARGET4-NOTES 9-10)
  valu.py cap13 CAP13 [--blind]          isolated-group form table I1 (TARGET4-NOTES section 8); --blind scores it once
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


# ---- batch 8 (cap8). Frozen 2026-12-17 before any blind dump was opened. ------------------------------------------
import struct as _st
UVF = [(3 + 2 * k) / 128 for k in range(16)] + [(37 + 2 * k) / 128 for k in range(8)]          # captri3.c vertex push block
FA = (6, 12, 20, 19, 29); FB = (22, 32, 38, 40, 50)                                         # F1: weights 1 2 4 8 16


def put(ws, bits, v):
    ws = list(ws)
    for i, b in enumerate(bits):
        ws[b // 32] = ws[b // 32] & ~(1 << b % 32) | ((v >> i) & 1) << b % 32
    return ws


def shmap(p):
    """value (f32 word) -> first shared register, from the shared DMA (vtxout.capture)"""
    import vtxout
    return {v: rs[0] for v, rs in vtxout.capture(p)['sh'].items()}


def sreg(sh, x): return sh.get(_st.unpack('<I', _st.pack('<f', x))[0])


def alu(p): return [ws for ws in vprog(p) if not is_out(ws) and ws != [0x8000031c]]


# M1: uniform/literal mat4 x vec4 attribute q (R4..R7). Row r = 4 groups c = 0..3: mul S(M[c][r]) * R4, then
# fma S * R(4+c) + T. Template = m_uq's groups with the A field and bit 41 cleared; A = shared register of the entry
# (F1 weights), bit 41 of the c = 3 group = r & 1 (temp ping-pong, T1), word 2 of the c = 2 group = W2[r] (measured).
M1_T = [[0x040407af, 0x80400048], [0x0444072b, 0x80400058], [0x0404072b, 0x00400059, 0], [0x04c0062b, 0x80400059]]
M1_W2 = [0x80000402, 0x80000410, 0x80000420, 0x80000402]


def m1(entries):
    """entries[r][c] = shared register of the matrix entry multiplying q[c] in output row r -> 16 groups"""
    out = []
    for r in range(4):
        for c in range(4):
            ws = put(M1_T[c], FA, entries[r][c])
            if c == 2: ws[2] = M1_W2[r]
            if c == 3: ws[1] |= (r & 1) << 9
            out.append(ws)
    return out


# K1: constants the vertex compiler does NOT load into shared registers (constant table) [fit cap8 c_scan*, cap7]
K1_TABLE = {2.0, 1.0, 0.5, 0.25, 0.125, 0.75, 3.0, 1.5, 4.0, 8.0, 16.0, 0.0625, 5.0, 6.0, 10.0, 0.1, 0.2, 1 / 3, 0.3, 0.6,
            -1.0, -2.0, -0.5}
# B-slot code of a table constant in `S * K` (bits 22 32 38 40 43 50 58 71 of a mul with A = S) [fit, one group each]
K1_B = {3.0: 0b10110011, 4.0: 0b00010111, 16.0: 0b10010111, 8.0: 0b11011011, 5.0: 0b11011000, 6.0: 0b00011001,
        1.5: 0b00011001, 10.0: 0b00110000, 0.0625: 0b00011101}
K1_BITS = (22, 32, 38, 40, 43, 50, 58, 71)


def cap8(a):
    D = a[0]; blind = '--blind' in a; bad = 0
    o = lambda n: os.path.join(D, 'out', n + '.va.ta3d')
    if not blind:
        # P1 control: z_k30 = cap7 k30 (vertex groups, fragment per-pixel program)
        k30 = os.path.join(os.path.dirname(D.rstrip('/')), 'cap7', 'out', 'k30_t4.va.ta3d')
        ok = vprog(o('z_k30')) == vprog(k30) and fprog(o('z_k30'))['pp'] == fprog(k30)['pp']
        print('P1 z_k30 = cap7 k30 word for word      ', ok); bad += not ok
        # M1 + F1 on the three matrix runs
        for n, ent, val in (('m_uq', lambda r, c: 4 * c + r, None), ('m_qu', lambda r, c: 4 * r + c, None), ('m_lit', None, True)):
            sh = shmap(o(n)); g = alu(o(n))
            if val: LM = [k / 64 for k in range(5, 36, 2)]; E = [[sreg(sh, LM[4 * c + r]) for c in range(4)] for r in range(4)]
            else: E = [[sreg(sh, UVF[ent(r, c)]) for c in range(4)] for r in range(4)]
            pr = m1(E); k = sum(x == y for x, y in zip(pr, g))
            print('M1/F1 %-6s groups byte for byte       %d of %d  (S up to S%d)' % (n, k, len(g), max(map(max, E))))
            bad += k != len(g)
        # K1 membership on the scans (DMA'd or not)
        import json
        spec = json.load(open(os.path.join(D, 'spec.json'))); kk = [0, 0]
        for n in sorted(spec):
            if not n.startswith('c_'): continue
            sh = shmap(o(n))
            for c in spec[n]['comps']:
                x = c[2][2]; kk[0] += (sreg(sh, x) is None) == any(abs(x - t) < 1e-6 for t in K1_TABLE); kk[1] += 1
        print('K1 table membership (scan constants)    %d of %d' % tuple(kk)); bad += kk[0] != kk[1]
        # H1: half attribute: h_ar16 operand q[c] = B R(4 + c // 2), odd c: word 2 bit 80 (3 words), bit 10 clear
        g = alu(o('h_ar16')); ok = sum(gr[0] >> 10 & 1 == 0 and g_(gr, (22, 32, 38)) == 4 + c // 2 and (len(gr) == 3 and gr[2] >> 16 & 1) == (c & 1)
                                       for c, gr in enumerate(g))
        print('H1 half operand: B = R(4+c/2), hi = b80 %d of %d' % (ok, len(g))); bad += ok != len(g)
        return 1 if bad else 0
    # ---- blind, once
    B = os.path.join(D, 'blind'); ob = lambda n: os.path.join(B, 'out', n + '.va.ta3d'); sc = []
    sh = shmap(ob('xb_maff')); g = alu(ob('xb_maff'))
    E = [[sreg(sh, UVF[4 * c + r]) for c in range(4)] for r in range(4)]; pr = m1(E)
    rows = [pr[4 * r + c] for r in range(4) for c in (1, 2, 3)]                   # c = 0 is an fma with C = b: not predicted
    sc.append(('M1 xb_maff c=1..3 groups in the program', sum(x in g for x in rows), len(rows)))
    sh = shmap(ob("xb_scan")); import json
    spec = json.load(open(os.path.join(B, 'spec.json')))
    vals = [c[2][2] for c in spec['xb_scan']['comps']]
    sc.append(('K1 xb_scan membership', sum((sreg(sh, x) is None) == (x in K1_TABLE) for x in vals), 4))
    gs = alu(ob('xb_scan')); hit = 0; tot = 0
    for x in vals:
        if x in K1_B: tot += 1; hit += any(g_(w, K1_BITS) == K1_B[x] for w in gs)
    sc.append(('K1 B-slot code of 3.0 / 4.0', hit, tot))
    ref = lambda d, n: os.path.join(D, d, n + '.va.ta3d') if d else o(n)
    sc.append(('H1 xb_hq vertex = h_q16 vertex', int(vprog(ob('xb_hq')) == vprog(o('h_q16'))), 1))
    sc.append(('P xb_hq fragment USC = h_q16 (c.y by DMA)', int(fprog(ob('xb_hq'))['pp'] == fprog(o('h_q16'))['pp']), 1))
    sc.append(('P xb_fcw fragment USC = f_cy (c.w by DMA)', int(fprog(ob('xb_fcw'))['pp'] == fprog(o('f_cy'))['pp']), 1))
    sc.append(('P xb_fsm fragment USC = f_sm', int(fprog(ob('xb_fsm'))['pp'] == fprog(o('f_sm'))['pp']), 1))
    sc.append(('P xb_two fragment USC = w_two16', int(fprog(ob('xb_two'))['pp'] == fprog(o('w_two16'))['pp']), 1))
    for t, k, n in sc: print('BLIND %-44s %d of %d' % (t, k, n))
    print('BLIND total %d of %d' % (sum(x[1] for x in sc), sum(x[2] for x in sc)))
    return 0


g_ = g

# ---- batch 13 (cap13): isolated single operations (one ALU group, result to a temp read by an output) -------------
# I1: such a group = TEMPLATE(op, operand kinds) with the register fields rewritten (F1; C = 14, 21, 25, regs < 8).
# Template and slot of each operand come from one fit run of the same key; a table constant keeps its template code.
FC = (14, 21, 25)
SLOTF = {'A': FA, 'B': FB, 'C': FC}
RIDX = {'z': 2, 'w': 3, 'q0': 4, 'q1': 5, 'q2': 6, 'q3': 7}


def operands(comp, sh):
    out = []
    for k, name, val in comp[1:]:
        if k == 'R': out.append(('R', RIDX[name]))
        else:
            r = sreg(sh, val)
            out.append(('S', r) if r is not None else ('K', val))
    return out


def ikey(op, ops):
    ks = [k for k, _ in ops]
    if op in ('mul', 'fma', 'nfma', 'add'): ks[:2] = sorted(ks[:2])
    return (op, tuple(ks))


def islots(ws, ops):
    """slot of every R/S operand: the unique slot whose F1 field equals its register (None if not unique)"""
    sl = []
    for k, r in ops:
        if k == 'K': sl.append(None); continue
        c = [s for s, f in SLOTF.items() if g(ws, f) == r]
        sl.append(c[0] if len(c) == 1 else None)
    return sl


def itemplates(D):
    import json
    spec = json.load(open(os.path.join(D, 'spec.json'))); T = {}
    for n in sorted(spec):
        if spec[n]['fam'] != 'I': continue
        p = os.path.join(D, 'out', n + '.va.ta3d'); a_ = alu(p)
        if len(a_) != 1: continue
        ops = operands(spec[n]['comps'][0], shmap(p)); sl = islots(a_[0], ops)
        if any(x is None for (k, _), x in zip(ops, sl) if k != 'K'): continue
        ks = [k for k, _ in ops]
        T.setdefault(ikey(spec[n]['comps'][0][0], ops), (n, a_[0], ops, sl))
    return T


def ipredict(T, op, ops):
    t = T.get(ikey(op, ops))
    if not t: return None
    n, ws, tops, tsl = t
    # pair operands by kind in template order (commutative pairs were sorted in the key)
    used = [False] * len(tops); ws = list(ws)
    for k, r in ops:
        j = next((j for j in range(len(tops)) if not used[j] and tops[j][0] == k and (k != 'K' or tops[j][1] == r)), None)
        if j is None: return None
        used[j] = True
        if k != 'K': ws = put(ws, SLOTF[tsl[j]], r)
    return ws


def cap13(a):
    import json
    D = a[0]; T = itemplates(D)
    if '--blind' not in a:
        print('I0 isolated fit groups with an unambiguous slot for every R/S operand: %d keys' % len(T))
        spec = json.load(open(os.path.join(D, 'spec.json'))); ok = 0
        steps = [n for n in sorted(spec) if n.endswith('_step') and n != T[('fma', ('R', 'S', 'S'))][0]]
        for n in steps:
            p = os.path.join(D, 'out', n + '.va.ta3d'); c = spec[n]['comps'][0]
            ok += ipredict(T, c[0], operands(c, shmap(p))) == alu(p)[0]
        print('I1 register steps (fma R S S, other registers) from the template run %s: %d of %d'
              % (T[('fma', ('R', 'S', 'S'))][0], ok, len(steps)))
        return 0
    B = os.path.join(D, 'blind'); spec = json.load(open(os.path.join(B, 'spec.json'))); ok = tot = np_ = 0
    for n in sorted(spec):
        if spec[n]['fam'] != 'I': continue
        p = os.path.join(B, 'out', n + '.va.ta3d'); c = spec[n]['comps'][0]; a_ = alu(p)
        pr = ipredict(T, c[0], operands(c, shmap(p)))
        if pr is None: np_ += 1; print('BLIND %-16s no template' % n); continue
        tot += 1; ok += len(a_) == 1 and pr == a_[0]; print('BLIND %-16s %s' % (n, 'R' if len(a_) == 1 and pr == a_[0] else 'W'))
    print('BLIND I1 isolated groups byte for byte %d of %d (%d without a template)' % (ok, tot, np_))
    return 0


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


# ------------------------------------------------------------------ section 9 / 10 checks (cap15, cap18, vs54, cap22)
def _fields(ws):
    bit = lambda b: (ws[b // 32] >> (b % 32)) & 1 if b // 32 < len(ws) else 0
    f = lambda bs: sum(bit(b) << i for i, b in enumerate(bs))
    return f([6, 12, 20, 19, 29, 28]), f([22, 32, 38, 40, 50])


def _rows(gs):
    """matrix rows: 4 consecutive 2/3-word groups with B = R0..R3 followed by a one-word output group"""
    out, i = [], 0
    while i + 4 < len(gs):
        w = gs[i:i + 4]
        if all(len(g) > 1 for g in w) and len(gs[i + 4]) == 1 and [_fields(g)[1] for g in w] == [0, 1, 2, 3]:
            out.append([_fields(g)[0] for g in w]); i += 5
        elif all(len(g) > 1 for g in w) and i + 5 < len(gs) and len(gs[i + 5]) == 1 and [_fields(g)[1] for g in w] == [0, 1, 2, 3]:
            out.append([_fields(g)[0] for g in w]); i += 6          # + u.b: one affine group after the four
        else: i += 1
    return out


def _fetch(p):
    import vtx
    B = vtx.load_va(p); s = vtx.rd(B, vtx.STREAM, 40); i = s.index(0x10001da8); gd = vtx.rd(B, vtx.PDS + s[i + 2], 24)
    reg = {}
    for k in range(4, len(gd) - 1):
        if gd[k + 1] != 7 or gd[k] & 0x7fff0000 and gd[k] >> 31 == 0 and gd[k] > 0x80000000: continue
        ao, n = (gd[k] >> 13) & 0x3f, gd[k] & 0x1fff
        off = (gd[k - 2] & 0xff) if gd[k - 1] == 0x80 else 0
        for j in range(n): reg[off // 4 + j] = ao + j                # record word -> register
    return {c: reg[4 + c] for c in range(4) if 4 + c in reg}


def sec9(a):
    """valu.py sec9 CAP15 CAP18 VS54 CAP22: rules of TARGET4-NOTES sections 9-10 over the captures; each line says whether
    the rule was written before (pred) or after (fit) the capture was read."""
    cap15, cap18, vs54, cap22 = a[:4]
    when = {cap15: 'after', cap18: 'after', vs54: 'before', cap22: 'before'}
    sc = []
    # P1 orientation: u.m * pos row r reads A = base + 4c + r; pos * u.m reads base + 4r + c
    for d in (cap15, cap18, vs54):
        for p in sorted(glob.glob(os.path.join(d, 'out', '*.va.ta3d')) + glob.glob(os.path.join(d, 'blind', 'out', '*.va.ta3d'))):
            n = name(p)
            try: rows = _rows(vprog(p))
            except (ValueError, TypeError): continue
            if len(rows) != 4: continue
            tr = n in ('p_order', 'xp_out2o')
            b = rows[0][0]
            ok = all(rows[r][c] == b + ((4 * r + c) if tr else (4 * c + r)) for r in range(4) for c in range(4))
            sc.append(('P1 column-major walk' + (' (pos*u.m)' if tr else ''), n, ok, when[d]))
    # V1' fetch registers (cap22 n_*): q.x used -> used components packed from R4 in component order, else R(4 + c)
    for p in sorted(glob.glob(os.path.join(cap22, 'out', 'n_*.va.ta3d')) + glob.glob(os.path.join(cap22, 'blind', 'out', 'xn_*.va.ta3d'))):
        n = name(p); used = sorted({'xyzw'.index(ch) for ch in n.split('_')[1] if ch in 'xyzw'})
        if n == 'n_pz': used = [1]
        got = _fetch(p)
        v1 = {c: 4 + used[0] + i for i, c in enumerate(used)}
        v1b = {c: 4 + i for i, c in enumerate(used)} if 0 in used else {c: 4 + c for c in used}
        sc.append(("V1  (pred, 4 + first + rank)", n, got == v1, 'before'))
        sc.append(("V1' (x used: packed, else natural)", n, got == v1b, 'after (written from cap22)'))
    tot = {}
    for rule, n, ok, w in sc:
        print('%-40s %-12s %-5s rule written %s' % (rule, n, 'OK' if ok else 'FAIL', w))
        k = (rule, w); t = tot.setdefault(k, [0, 0]); t[0] += ok; t[1] += 1
    for (rule, w), (r, m) in tot.items(): print('TOTAL %-40s written %-28s %d/%d' % (rule, w, r, m))
    return 0


if __name__ == '__main__':
    a = sys.argv[1:]
    if not a or a[0] not in ('dump', 'check', 'abank', 'cap8', 'cap13', 'sec9'): print(__doc__); sys.exit(2)
    sys.exit({'check': check, 'abank': abank, 'cap8': cap8, 'cap13': cap13, 'sec9': sec9, 'dump': lambda x: dump(x) or 0}[a[0]](a[1:]))
