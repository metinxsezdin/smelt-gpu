#!/usr/bin/env python3
"""Fragment intrinsics and tile reads from named fields (pvr/INTR-NOTES.md section 7).

  intr.py check INTR1          rebuild every captured group of INTR1/fit/out (per-draw and per-pixel programs) from
                               named fields + a captured residual shape; prints counts (named-field groups vs templates)
  intr.py blind INTR1          score the frozen predictions BLIND below on INTR1/blind/out (once; rules frozen first)
  intr.py tiles SP             tile-read rule on cap6 + cap10 (fit) and cap14 (held out)
Vendor bytes are read from the scratchpad at run time; only single-group templates are kept here.

Fields (bit n of a group = bit n%32 of word n/32). [fit] = rules made from the intr1 fit runs only.
  A 6,12,20 | B 22,32,38 +8*50 | C 14,21,25 +8*37 | dst 4,16,24 | mul 7 | add 13 | min 17+44+53 | max min+48
  negA 47 | negC 52                                    (ISA-FRAG 3.3, earlier)
  sat 75   word-2 bit 75: saturate. Set in every clamp(x,0,1) whose result is used again (sat_a 3, sat_h 1,
           sat_one 1, h_sat 1); absent when the clamp goes straight to the unorm output (sat_h ch1) [fit 6/6 groups]
  clamp(x,lo,hi) with other bounds: one max group then one min group per component [fit: clamp_u/k/mid 6/6 comps]
  f16 fma (h_fma, uniforms, per-draw program): fma groups as f32 (A*B+C); the +0.0 channel is a mul; A = the higher
           register of the pair; new constant index C5 = 0.0625 [fit n=1]
Tile read (one-word, low 6 bits 0x2c): 802008ac | rev3(off)<<13 | 0x400 (2 words) | dest: reg1 -> bit 12, reg2 -> bit 8
  [dest fit: consumer C field = 1 (cap10 i05) and 2 (cap6 zz_i03, cap10 i03/i10)]. The format is not in the word
  (RGBA8 and R32F at offset 1 both 802088ac). Second read in a program (8021466c, 802477ec, 8020836c): refused.
"""
import glob, json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import frag_fields as FF  # noqa: E402

F = dict(A=(6, 12, 20), B=(22, 32, 38, 50), C=(14, 21, 25, 37), dst=(4, 16, 24), mul=(7,), add=(13,),
         mn=(17, 44, 53), mx=(48,), negA=(47,), negC=(52,), sat=(75,))
TEMPLATES = {'34f3a2f8 a5a60908', '4301e1e0 d091a13a', '4302e1e0 d091a15a', '030161c0 d091201a', '800101dc',
             '8000031c', '80000b1c', '8000071c', '04828e0b 80400800', '4067e84a 80010838', 'ad80101a', '94e080b8'}


def get(ws, bits): return sum(((ws[b // 32] >> (b % 32)) & 1) << i for i, b in enumerate(bits) if b // 32 < len(ws))


def put(ws, bits, v):
    ws = list(ws)
    for i, b in enumerate(bits):
        if b // 32 < len(ws): ws[b // 32] = ws[b // 32] & ~(1 << b % 32) | ((v >> i) & 1) << (b % 32)
    return ws


def fields(ws): return {k: get(ws, b) for k, b in F.items()}
def residual(ws):
    for k, b in F.items(): ws = put(ws, b, 0)
    return ws


def encode(res, **fl):
    """residual shape (captured) + named field values -> words"""
    ws = list(res)
    for k, v in fl.items(): ws = put(ws, F[k], v)
    return ws


def kind(ws):
    if len(ws) == 1: return 'one'
    if len(ws) > 3: return 'store'
    f = fields(ws)
    if f['mn'] == 7: return 'max' if f['mx'] else 'min'
    if len(ws) == 3 and f['sat']: return 'sat'
    return 'mul' if f['mul'] else 'add' if f['add'] else 'fma'


def load(p):
    B = FF.load_dump(p); r = dict(perdraw=[], perpixel=[])
    for base in (0xda0001f000, 0xda00020000):
        for x in (FF.words(B, base, 0x40) or []):
            if 0x90000 <= x < 0x94000:
                pr = FF.prog(B, FF.usc(x)); e = [i for i, v in enumerate(pr) if v in (0x80000b1c, 0x8000071c)]
                if e: r['perdraw'] = FF.groups(pr[:e[0] + 1]); break
        if r['perdraw']: break
    pdu = FF.words(B, FF.PP_DOUTU, 2); r['perpixel'] = FF.groups(FF.prog(B, FF.usc(pdu[0])))
    return r


def runs(d): return {os.path.basename(p).split('.')[0]: load(p) for p in sorted(glob.glob(d + '/*.va.ta3d'))}


def check(d):
    R = runs(d); n = named = tmpl = bad = 0; shapes = set()
    for name, r in R.items():
        for g in r['perdraw'] + r['perpixel']:
            n += 1; key = ' '.join('%08x' % w for w in g)
            if key in TEMPLATES or len(g) == 1: tmpl += 1; continue
            res = residual(g); shapes.add(tuple(res))
            if encode(res, **fields(g)) != g: bad += 1
            named += 1
    print('groups %d: named-field ALU groups %d (distinct residual shapes %d, captured, not decoded), templates/one-word %d, '
          'mismatches %d' % (n, named, len(shapes), tmpl, bad))
    return bad


# ---------------------------------------------------------------- frozen blind predictions (written before any blind dump)
BLIND = {
    'B_sat': dict(prog='perpixel', sat=2),                  # clamp(c.w*H*3)*0.5 and clamp(c.x-H)+0.1: both used again
    'B_clamp': dict(prog='perpixel', max=2, min=2),          # clamp(v2, c.yx, c.ww)
    'B_h_sat': dict(prog='perpixel', sat=1),                 # clamp(h.w*2-hh)*0.5
    'B_h_fma': dict(prog='perdraw', fma=3, mul=1, C=[5, 6, 9]),  # fma(h.yxwz, h, (0, .125, .25, .0625)), ao 4
}


def blind(d):
    R = runs(d); ok = tot = 0
    for name, P in BLIND.items():
        gs = [g for g in R[name][P['prog']] if ' '.join('%08x' % w for w in g) not in TEMPLATES and len(g) > 1]
        ks = [kind(g) for g in gs]
        for k, v in P.items():
            if k == 'prog': continue
            got = sorted(fields(g)['C'] for g in gs if kind(g) == 'fma') if k == 'C' else ks.count(k)
            tot += 1; ok += got == v; print('%-8s %-4s predicted %-10s got %-10s %s' % (name, k, v, got, 'ok' if got == v else 'MISS'))
    print('blind %d/%d' % (ok, tot)); return ok != tot


# ---------------------------------------------------------------- tile reads
def rev3(o): return (o & 1) << 2 | (o & 2) | (o >> 2 & 1)
def tile_read(off, words, dest=0):
    if dest not in (0, 1, 2) or off > 7 or (words == 2 and off & 1): raise ValueError('not decoded')
    return 0x802008ac | rev3(off) << 13 | (0x400 if words == 2 else 0) | {0: 0, 1: 0x1000, 2: 0x100}[dest]


def tread_fields(w):
    o = (w >> 13) & 7; return dict(off=rev3(o), words=2 if w & 0x400 else 1, dest={0: 0, 0x1000: 1, 0x100: 2}.get(w & 0x1100))


def tiles(sp):
    for cap, tag in (('cap6', 'fit'), ('cap10', 'fit'), ('cap14', 'held')):
        n = ok = 0
        for p in sorted(glob.glob('%s/%s/out/*.va.ta3d' % (sp, cap))):
            r = load(p); pp = [w for g in r['perpixel'] for w in g]
            for w in pp:
                if w & 0x3f == 0x2c and w >> 31 and (w & 0xffff0000) == 0x80200000 and w & 0xff == 0xac:
                    f = tread_fields(w); n += 1
                    try: ok += tile_read(**f) == w
                    except (ValueError, KeyError): pass
        print('%-5s %-4s first-form tile reads rebuilt %d/%d' % (cap, tag, ok, n))


def _main():
    a = sys.argv[1:]
    if not a: print(__doc__); sys.exit(2)
    if a[0] == 'check': sys.exit(1 if check(a[1] + '/fit/out') else 0)
    if a[0] == 'blind': sys.exit(blind(a[1] + '/blind/out'))
    if a[0] == 'tiles': tiles(a[1]); sys.exit(0)


# ---------------------------------------------------------------- tile read mix: o = read.sw * 0.5 + p.c.sw * 0.5 (section 9)
# Fields fitted on cap6 i02 + tr1 t2/t3 (12 one-word groups); r/u tested on tr1 t4 (3 groups, not used to fit).
#   one-word add group (read channel + uniform channel into a temp slot): read channel r = bit 14 + 2 x bit 21,
#   uniform channel u = bit 6 + 2 x bit 12 (relative to ao 4; other ao not seen), temp slot = bit 4 (1 first, 0 second)
#   then per pair a mul x 0.5 (A = 42) reading slot B 1 / 0 into output register D 0 / 1 (2-word = low half, 3-word = high)
# Single-group templates (field bits cleared) and the write word are measured, not decoded (write source open).
ADD1 = 0x8404272b          # one-word add, r/u/slot bits cleared
MULS = [[0x14489e85, 0x8040080c], [0x14089e85, 0x0040080c, 0x80000500], [0x14489e95, 0x8040080c], [0x14889e95, 0x0040080c, 0x80000500]]
UNPACK = [0x400381ca, 0x80731210]
MIXWRITE = 0x805264ea


def tile_mix(read_sw=(0, 1, 2, 3), uni_sw=(0, 1, 2, 3), ao=4, scale=0.5, read_dest=0):
    if scale != 0.5 or ao != 4 or read_dest != 0: raise ValueError('only scale 0.5, push at ao 4, read dest 0 are fitted')
    g = [list(UNPACK)]
    for p in (0, 1):
        for k in (0, 1):
            c = 2 * p + k; r, u = read_sw[c], uni_sw[c]
            g.append([ADD1 | (r & 1) << 14 | (r >> 1) << 21 | (u & 1) << 6 | (u >> 1) << 12 | (1 - k) << 4])
        g += [list(MULS[2 * p]), list(MULS[2 * p + 1])]
    return g + [[MIXWRITE]]


def check_mix(sp):
    cases = {('cap6', 'i02_mix'): ((0, 1, 2, 3), (0, 1, 2, 3)), ('cap10', 'i01_rep'): ((0, 1, 2, 3), (0, 1, 2, 3)),
             ('tr1', 't2_rswz'): ((1, 0, 3, 2), (0, 1, 2, 3)), ('tr1', 't3_cswz'): ((0, 1, 2, 3), (3, 2, 1, 0))}
    for (c, n), (rs, us) in cases.items():
        r = load('%s/%s/out/%s.va.ta3d' % (sp, c, n)); pp = r['perpixel']
        i = pp.index([0x800101dc]); got = pp[i + 2:-1]
        print('%-6s %-9s rebuilt %s' % (c, n, 'identical' if got == tile_mix(rs, us) else 'DIFFERENT'))
    r = load('%s/tr1/out/t4_three.va.ta3d' % sp); ones = [g[0] for g in r['perpixel'] if len(g) == 1 and g[0] >> 24 == 0x84]
    want = [(2, 0), (1, 1), (0, 2)]
    ok = sum(((w >> 14 & 1) | (w >> 21 & 1) << 1, (w >> 6 & 1) | (w >> 12 & 1) << 1) == x for w, x in zip(ones, want))
    print('held out t4: read/uniform channel fields %d/%d' % (ok, len(want)))


# ---------------------------------------------------------------- canonical write word (section 11), named option, refuses by default
# form = write word with the open bits (8-14, 16, 20-23) cleared; it keeps the fields that matter
# (tile offset 17-19, register pair 15, top byte incl. blend, low byte incl. end bits 6/7).
# Only forms that passed on the phone with the word below are allowed. Open bits are the vendor's most frequent value.
WWORD_OPEN = sum(1 << b for b in list(range(8, 15)) + [16] + list(range(20, 24)))
# labels: 'own run passed' | 'vendor word seen in N programs' (allowed if N >= 2) | 'single program' (refused)
# N = distinct per-pixel programs in 991 captures (intrdec/wr7.py), same word, same form.
CANON_WRITE = {
    0x8002006a: (0x80126c6a, 'own run passed', 35),     # 2 own programs: blurBL (own3, own5 8012686a/8013686a same hash)
                                                         # and HM1 hm_own/hm_job (compiled word list ends 0000029c 80040000 8012686a)
    0xf40200aa: (0xf4b234aa, 'own run passed', 1),      # q6/q7/g3 (TEXTURE-NOTES 12.4/13.6)
    0x800000aa: (0x800076aa, 'vendor word seen in N programs', 2),
    0xf402006a: (0xf4b22c6a, 'vendor word seen in N programs', 2),  # ALU colour: capbl2 pc1, pc3
}
# colour straight from the iterator (after 0000029c 80040000): the vendor clears bit 10 (8012686a, f4b2286a)
ITER_WRITE = {
    0x8002006a: (0x8012686a, 'own run passed', 19),     # HM1 own runs; bl3_vary_nb
    0xf402006a: (0xf4b2286a, 'vendor word seen in N programs', 2),  # bl3_vary_pm, capbl2 pc2
}


def canonical_write(form, iterator=False):
    form &= ~WWORD_OPEN & 0xffffffff
    e = (ITER_WRITE if iterator and form in ITER_WRITE else CANON_WRITE).get(form)
    if not e or (e[1] != 'own run passed' and e[2] < 2):
        raise ValueError('write form %08x: %s; refused' % (form, e[1] if e else 'not in table'))
    return e[0]


if __name__ == '__main__':
    if sys.argv[1:2] == ['wword']: print('%08x' % canonical_write(int(sys.argv[2], 16))); sys.exit(0)
    if sys.argv[1:2] == ['mix']: check_mix(sys.argv[2]); sys.exit(0)
    _main()
