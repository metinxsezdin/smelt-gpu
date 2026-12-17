#!/usr/bin/env python3
"""Vertex output groups (one-word USC groups, low 7 bits 0x3a, bit 31 set): destination slot + source decode, read
from one set of captures and tested slot by slot on the others. See pvr/VERTEX-NOTES.md section 10.

  vtxout.py DIR...        DIR = folders with genvert vadumps vNN_*.va.ta3d (vendor data, never in the repository)
  vtxout.py dec WORD...   decode output-group words

Decode ([fit] on FIT, everything else held out):
  dst  = bit 7 | bits 8-9 << 1 | bit 19 << 3 | bit 28 << 4   output slot: 0-3 = gl_Position x y z w, then varyings
         (packed, smooth before flat, each location in order), then point size / clip distance
  src  = bits 12-13 | bit 15 << 2 | bit 26 << 3 | bit 29 << 4   register number
  (bits 28/29 fit on o07_n4 of cap5 [FIT5]; bits 19/26 confirmed held out on cap5 with distinct sources)
  bank = bit 18 (1: unified-store register R, where the vertex fetch puts the attributes at ao..; 0: shared S)
  bit 14 = 1 with bank 1, 0 with bank 0 in every sample [meas]; bits 16-17 non-zero = ALU-written temp (T) [meas]
  bits 10-11 = 1,2,3,1,2,3... over the output groups of a program (not slot, not source) [meas, meaning unk]
Per capture the tool reads the vertex PDS (fetch ctrl ao) and the shared DMAs (ao, count, the DMA'd words), turns every
gl_Position / varying component of the GLSL source (SRC, from sh/genvert.py) into an expected source (Rn = fetch ao +
attribute word, Sn = shared register that holds the literal) and checks, slot by slot, that the group with that dst
reads that source, and that the dst values are exactly 0..n-1 once each. ALU-computed components (None) only need a
group with that dst.
"""
import json, os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from vtx import load_va, rd, usc_groups, PDS, USC, STREAM  # noqa: E402

FIT = ['v00_vb', 'v01_yx', 'v06_ord', 'v22_vary', 'v24_v2', 'v25_two']   # the rule was read from these (2026-12-17)
FIT5 = ['o07_n4', 'o17_psize_v', 'o21_flatmix']   # cap5: bits 28/29, psize after the varyings, flat after smooth
# Slot layout fixes for cap5 runs whose src.json (written before the runs) lacks a slot or used location order:
# ('append', v) = point size / clip literal after the varyings; ('flat', [locs]) = these vec4 locations go last
LAYOUT = {'o17_psize_v': ('append', 3.), 'o18_clip_v': ('append', .75), 'o21_flatmix': ('flat', [0])}

F = lambda x: struct.unpack('<I', struct.pack('<f', x))[0]
C = [33 / 255, 90 / 255, 150 / 255, 195 / 255]
# per variant: output components in slot order. 'Ai' = attribute word i of the first fetch, float = literal,
# None = computed by ALU groups first; 'Bi' = word i of the second fetch. A batch folder's src.json (sh/genvout.py)
# adds its runs
SRC = {
    'v00_vb': ['A0', 'A1', .5, 1.], 'v01_yx': ['A1', 'A0', .5, 1.], 'v02_zw': ['A0', 'A1', .25, 1.],
    'v03_w1z': ['A0', 'A1', 1., 1.], 'v04_z0': ['A0', 'A1', 0., 1.], 'v06_ord': [1., .5, 'A1', 'A0'],
    'v18_const': [0., 0., .5, 1.], 'v14_vid': [None, 0., .5, 1.], 'v05_xx': ['A0', None, .5, 1.],
    'v15_iid': [None, None, .5, 1.], 'v16_vonly': [None, None, .5, 1.], 'v17_k': [None, None, .5, 1.],
    'v20_tmp': [None, None, .5, 1.], 'v21_tmp8': ['A0', 'A1', .5, 1.], 'v29_w2': [None, None, 1., 2.],
    'v30_neg': [None, None, .5, 1.], 'v27_psize': ['A0', 'A1', .5, 1., 1.], 'v28_clip': ['A0', 'A1', .5, 1., 1.],
    'v22_vary': ['A0', 'A1', .5, 1.] + C, 'v23_flat': ['A0', 'A1', .5, 1.] + C,
    'v24_v2': ['A0', 'A1', .5, 1.] + C[:2], 'v25_two': ['A0', 'A1', .5, 1.] + C + [0., 0., 0., 0.],
    'v26_attr': ['A0', 'A1', .5, 1., None, None, .25, 1.],
    'v07_vec3': ['A0', 'A1', 'A2', 1.], 'v08_vec4': ['A0', 'A1', 'A2', 'A3'], 'v09_loc1': ['A0', 'A1', .5, 1.],
    'v10_off8': ['A0', 'A1', .5, 1.], 'v11_two': [None, None, .5, 1.], 'v12_bind2': [None, None, .5, 1.],
    'v13_inst': ['A0', 'A1', .5, 1.], 'v19_pc': [None, None, None, None],
}


def dec(w):
    dst = (w >> 7 & 1) | (w >> 8 & 3) << 1 | (w >> 19 & 1) << 3 | (w >> 28 & 1) << 4
    r = (w >> 12 & 3) | (w >> 15 & 1) << 2 | (w >> 26 & 1) << 3 | (w >> 29 & 1) << 4
    if w >> 16 & 3: src = 'T%d.%d' % (w >> 16 & 3, r)     # ALU temp: register numbering not decoded
    else: src = ('R%d' if w >> 18 & 1 else 'S%d') % r
    return dict(dst=dst, src=src, ctr=w >> 10 & 3, last=w >> 25 & 1, b14=w >> 14 & 1, bank=w >> 18 & 1)


def enc(dst, src, ctr, last, base):
    """Re-encode slot/source into a vendor word `base` (all other bits kept). src 'Sn' or 'Rn'."""
    r = int(src[1:]); assert dst < 32 and r < 32
    w = base & ~(1 << 7 | 3 << 8 | 1 << 19 | 1 << 28 | 3 << 12 | 1 << 15 | 1 << 26 | 1 << 29 | 3 << 10)
    w |= (dst & 1) << 7 | (dst >> 1 & 3) << 8 | (dst >> 3 & 1) << 19 | (dst >> 4 & 1) << 28
    w |= (r & 3) << 12 | (r >> 2 & 1) << 15 | (r >> 3 & 1) << 26 | (r >> 4 & 1) << 29 | ctr << 10
    return w


def capture(p):
    B = load_va(p); s = rd(B, STREAM, 40)
    i = s.index(0x10001da8)                     # vertex PDS code word; the 7 shared words precede it only if present
    vcode = (s[i] & 0xfffffff) << 4; d = rd(B, PDS + s[i + 2], 24); code = rd(B, PDS + vcode, 4)
    usc = None; fao = []
    for w in code:
        if w >> 28 == 0xf and w & 7 == 2:
            q = (w >> 3) & 0x7f; usc = USC + (d[2 * q - 4] << 2)
        elif w >> 30 == 0 and w:                # vertex fetch: ctrl q = bits 0-3 -> ao of its attribute words
            fao.append((d[2 * (w & 0xf) - 4] >> 13) & 0x1fff)
        if w >> 28 == 0xf and (w >> 26) & 1: break
    sh = {}
    if i == 22:                                 # shared program present: DOUTD list, first-fit layout
        sd = rd(B, PDS + s[4], 8); dm = [(sd[0] | sd[1] << 32, sd[2])]
        if not sd[2] >> 31: dm.append((sd[4] | sd[5] << 32, sd[3]))
        for a, c in dm:
            ao, n = (c >> 13) & 0x1fff, c & 0xfff
            for j, v in enumerate(rd(B, a, n) or []): sh.setdefault(v, []).append(ao + j)
    groups = [g[0] for g in usc_groups(B, usc) if len(g) == 1 and g[0] & 0x7f == 0x3a]
    return dict(fao=fao or [0], sh=sh, groups=groups)


def layout(name):
    v = list(SRC[name]); fx = LAYOUT.get(name)
    if fx and fx[0] == 'append': v.append(fx[1])
    elif fx and fx[0] == 'flat':
        locs = [v[4 + 4 * l:8 + 4 * l] for l in range((len(v) - 4) // 4)]
        v = v[:4] + sum([x for l, x in enumerate(locs) if l not in fx[1]], []) + sum([locs[l] for l in fx[1]], [])
    return v


def shreg(c, x):
    """shared registers holding float x (src.json floats are rounded: match within 1e-6 relative)"""
    r = []
    for v, rs in c['sh'].items():
        f = struct.unpack('<f', struct.pack('<I', v))[0]
        if abs(f - x) <= 1e-6 * max(1., abs(x)): r += rs
    return sorted(r)


def expected(name, c):
    out = []
    for v in layout(name):
        if v is None: out.append(None)
        elif isinstance(v, str): out.append('R%d' % (c['fao']['AB'.index(v[0])] + int(v[1:])) if 'AB'.index(v[0]) < len(c['fao']) else 'R?')
        else: out.append('/'.join('S%d' % r for r in shreg(c, v)) or 'S?')   # any register holding it
    return out


def main(a):
    if not a: print(__doc__); return 1
    if a[0] == 'dec':
        for x in a[1:]: print(x, dec(int(x, 16)))
        return 0
    tot = {'fit': [0, 0, 0, 0], 'held-out': [0, 0, 0, 0]}
    for dr in a:
        for sj in (os.path.join(dr, 'src.json'), os.path.join(dr, '..', 'src.json')):   # genvout batches
            if os.path.exists(sj): SRC.update(json.load(open(sj))); break
        for name in sorted(SRC):
            p = os.path.join(dr, name + '.va.ta3d')
            if not os.path.exists(p): continue
            c = capture(p); part = 'fit' if name in FIT + FIT5 else 'held-out'
            exp = expected(name, c); g = [dec(w) for w in c['groups']]
            by = {}
            for x in g: by.setdefault(x['dst'], []).append(x['src'])
            uniq = all(len(v) == 1 for v in by.values()) and sorted(by) == list(range(len(exp)))
            rt = all(enc(x['dst'], x['src'], x['ctr'], 0, w) == w for x, w in zip(g, c['groups']) if x['src'][0] in 'RS')
            uniq = uniq and rt                   # encoder round trip on every R/S group
            ok = 0
            for k, e in enumerate(exp):
                got = by.get(k, ['-'])[0]
                ok += got != '-' if e is None else got in e.split('/')
            t = tot[part]; t[0] += ok; t[1] += len(exp); t[2] += ok == len(exp) and uniq; t[3] += 1
            print('%-10s %-8s %s slots %d/%d, %s  exp %s  got %s' % (
                name, part, 'OK  ' if ok == len(exp) and uniq else 'MISS', ok, len(exp),
                'dst 0..n-1 once' if uniq else 'dst NOT 0..n-1 once', exp,
                ' '.join('%d<%s' % (x['dst'], x['src']) for x in g)))
    for k, (s, n, cp, nc) in tot.items(): print('%s: captures %d/%d, slots %d/%d' % (k, cp, nc, s, n))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
