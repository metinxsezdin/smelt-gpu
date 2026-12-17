#!/usr/bin/env python3
"""Several draws in one render pass, indexed draws and per-draw scissor, on top of mkown's linear 32x32 input
(DRAWS-NOTES.md). Nothing vendor-made is stored here; mkown reads its COPIED ranges from BASE at run time.

  mkdraws.py BASE OUT SET        write OUT/SET/{tri.cmd,tri_va.bin,labels.txt,expect.txt} (SET = name or 'all')
  mkdraws.py check CAPDIR        rebuild the draw-dependent objects of c00, md00, md02, md03, md06, sc00-sc03 and
                                 compare them word for word with the captures (cap4/out)
  mkdraws.py verify OUT/SET LOG  compare a rawtri --nocopy log (TGT lines) with OUT/SET/expect.txt

Layout rules (vendor allocator, [fit c00/md00/md02, test md06/md03/sc*]):
- constants (CONSTS = 0x8000375000): draw 0: push block +0 (vertex v[3],n at +0, colour at +0x20), literals +0x100,
  state +0x110 (header 0x00ff0d87, 0x5c bytes), records at state + pad16(bytes), tail; draw k > 0 starts at the
  previous tail + 0x10: push block (0x100), literals (+0x100, a copy), 2-word state {0x80, fs data offset} (+0x110),
  records (+0x120), tail; then term (prev tail + 0x10), bg data source term + 0x30, eot term + 0x40.
- PDS data (0xda0001f000): vs block (draw 0 only, shared), then per draw fs block (0x20) and sh block (0x30); then
  render, bg, eot blocks (0x10 each). 3D +0x54 / +0x1d0 / +0x1e8 = their offsets.
- term word 5 = (eot offset - 0x1f000) / 8 - 1 [fit 0x11 one draw, 0x1b two draws; = 0x11 + 10 (draws - 1) for
  these uniform blocks, so the rules cannot be told apart here].
- state record (0x8000020d80) = {(term + 0x10) >> 3, ., term + 0x20} [meas c00/md00].
- per-draw scissor for k > 0: the draw-0 block form repeated (09000000 scissor, 09000000 W H, 08000000 3 0a000000
  st stw) [guess: no capture changes the scissor between draws].
"""
import os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import mkown, vtx, texstate, mksize  # noqa: E402
from mksize import f32  # noqa: E402

GEN, PDS, USC = 0x8000000000, 0xda00000000, 0xe000000000
CONSTS, PDS_DATA, STREAM = mkown.CONSTS, 0xda0001f000, 0xeb00002000
LITS = [0x55555556, f32(0.5), f32(1.0), 6]
H0 = 0x00ff0d87
INDEX_AREA = CONSTS + 0x4000           # our index buffers (inside the constants buffer, GPU-readable)
BASE_PX = [(8, 24), (24, 24), (16, 8)]  # rawtri's baseline triangle in pixels (CORNERS (-.5,.5) (.5,.5) (0,-.5))
RAWTRI_COLOUR = 0xc3965a21             # rawtri --kick c3965a21 0 writes draw 0's corners (baseline) and colour
CLEAR = 0xff400000


def r4(n): return (n + 3) // 4 * 4


def viewport_item(vp):
    """PPP viewport item {a0 = x + w/2, m0 = w/2, a1 = y + h/2, m1 = h/2, a2 = 0, m2 = 1} [cap11 fit v1 v3, test v4 v5 v6]."""
    x, y, w, h = vp
    return [f32(x + w / 2), f32(w / 2), f32(y + h / 2), f32(h / 2), 0, f32(1.0)]


def pdsdata(dmas, usc, hi, preload=0, w=None):
    code, data = vtx.dma_program(dmas, usc, hi, preload=preload, w=w)
    return code, data


def layout(draws, consts=CONSTS, pds_data=PDS_DATA, size=(32, 32), eot_word=0x04001100):
    """draws: list of dicts {push: [7 words], colour: [4 words] (operands), count, first, index (None or
    {va, bits}), sc (x, y, w, h) or None}. Returns (stream words, {addr: words}, info)."""
    o = {}
    # PDS data: vs (shared), then per draw fs + sh
    vs_code, vs_data = pdsdata([], mkown.U_VS, 2, preload=vtx.VS_PRELOAD, w=(0x60, 0x80000001))
    area = []; off = {}
    def add(name, ws, n):
        off[name] = pds_data - PDS + 4 * len(area); area.extend(ws + [0] * (n - len(ws)))
    add('vs', vs_data, r4(len(vs_data) + vtx.VS_PRELOAD))
    p = consts; tails = []; s = []; term = None
    for k, d in enumerate(draws):
        push, lit = p, p + 0x100
        o[push] = list(d['push']); o[push + 0x20] = list(d['colour']); o[lit] = list(LITS)
        _, fs = pdsdata([(push + 0x20, 1, 4)], mkown.U_FRAG, 2); add('fs%d' % k, fs, r4(len(fs)))
        _, sh = pdsdata([(push, 1, 7), (lit, 0xa, 4)], mkown.U_SH, 0); add('sh%d' % k, sh, r4(len(sh)))
        st = p + 0x110
        vp = d.get('vp')
        hdr = H0 if k == 0 else (0x880 if vp else 0x80)
        if k: o[st] = [hdr, off['fs%d' % k]] + (viewport_item(vp) if vp else [])
        dd = dict(st=st, header=hdr, count=d['count'], first=d['first'], index=d['index'])
        blk, objs, stw, nxt = texstate.draw_objects(dd); o.update(objs)
        if d.get('vo'): o[nxt - 0x30 if d['index'] else nxt - 0x20][3] = d['vo'] & 0xffffffff  # draw record word 3 = vertexOffset [cap11]
        if k == 0 and vp: o[st + 0x20] = viewport_item(vp)   # draw 0: the viewport item of the full PPP state [cap11]
        tail = nxt - 0x10
        o[tail] = [0, 0, 4, 0x20000000] if d['index'] else [0, 0x10000000, 0, 0]
        shw = [0x08000000, 0x04800000, 0x1db0, 0x10000 | (r4(len(sh)) // 4) << 1, off['sh%d' % k], 0]
        if k == 0:
            sc = d.get('sc') or (0, 0) + size; v0 = vp or (0, 0) + size
            s += shw + [0, 0x09000000] + texstate.scissor(*sc) + [1, 0x09000000] + texstate.scissor(*v0) + [1,
                    0x08000000, 3, 0x0a000000, (st - GEN) >> 2, stw]
        elif d.get('sc') is not None or vp:
            # [cap11 fit s1-s3 v3 v6, test s4 s5 v5]: one 09000000 rect block per changed rectangle, scissor first, then
            # viewport; last block word 3 = 2, others 1; word 6 of the sh block = 1 when the first block is the viewport
            rects = ([d['sc']] if d.get('sc') is not None else []) + ([vp] if vp else [])
            s += shw + [int(d.get('sc') is None)]
            for j, r in enumerate(rects): s += [0x09000000] + texstate.scissor(*r) + [2 if j == len(rects) - 1 else 1]
            s += [0x0a000000, (st - GEN) >> 2, stw]
        else:
            s += shw + [(st - GEN) >> 2, stw]
        s += [0x08200000, 0x04027e00, 0x10001da8, vtx.vin22({}) | (r4(len(vs_data) + vtx.VS_PRELOAD) // 4) << 1,
              off['vs'], 0, 0x00200080] + blk
        term = nxt; p = nxt
    w5 = 4 * len(s) // 8 + 1          # term word 5 = byte offset of the term word in the stream / 8 + 1 [219/219 captures]
    s += [(term - GEN) >> 2, 0x0100c020, 0, 0]
    add('render', [(mkown.U_EOR - USC) >> 2, 0, 0], 4)
    add('bg', [(term + 0x30) & 0xffffffff, (term + 0x30) >> 32, vtx.ctrl(0, 1)], 4)
    add('eot', [(term + 0x40) & 0xffffffff, (term + 0x40) >> 32, vtx.ctrl(0, 1)], 4)
    o[term] = [0x02000000, 0, 0, 0, 0x400, w5, 0, 0, 0, 0, 1, 0, CLEAR, 0, 0, 0, eot_word]
    o[pds_data] = area
    info = dict(off=off, term=term, w5=w5, staterec=[(term + 0x10 - GEN) >> 3, (term + 0x20) & 0xffffffff])
    return s, o, info


# ------------------------------------------------------------------ the test sets (pixel coordinates)
def ndc(px): return f32(px / 16.0 - 1.0)


def push_of(corners, n):
    w = []
    for x, y in corners: w += [ndc(x), ndc(y)]
    return w + [n]


def colw(c): return [f32((c >> 8 * i & 0xff) / 255.0) for i in range(4)]


def D(corners, colour, n=1, count=3, first=0, index=None, sc=None, vp=None, vo=0):
    return dict(corners=corners, colour=colour, n=n, count=count, first=first, index=index, sc=sc, vp=vp, vo=vo)


GREEN, BLUE, YELLOW, MAGENTA, WHITE = 0xff00ff00, 0xffff0000, 0xff00ffff, 0xffff00ff, 0xffffffff
B0 = lambda **k: D(BASE_PX, RAWTRI_COLOUR, **k)
IB = {'r3': [2, 1, 0], 'r6': [2, 1, 0, 5, 4, 3]}
SETS = {
    'd2': [B0(), D([(1, 1), (11, 1), (1, 7)], GREEN)],
    'd4': [B0(), D([(1, 1), (11, 1), (1, 7)], GREEN), D([(31, 1), (21, 1), (31, 7)], BLUE),
           D([(12, 18), (30, 18), (12, 30)], YELLOW)],
    'i16': [B0(index=('r3', 16))],
    'i32f': [B0(index=('r3', 32)), D([(2, 2), (12, 2), (2, 30)], GREEN, n=2, first=3, index=('r6', 32))],
    'sc': [B0(sc=(8, 12, 16, 8)), D([(0, 0), (30, 0), (0, 30)], GREEN, sc=(2, 2, 6, 20))],
    'vp': [B0(vp=(4, 0, 24, 16)), D([(0, 0), (32, 0), (0, 32)], GREEN, vp=(16, 16, 16, 16)),
           D([(32, 32), (0, 32), (32, 0)], BLUE)],
    'vo': [B0(index=('r3', 16)), D([(2, 2), (12, 2), (2, 30)], GREEN, n=2, first=3, index=('r6', 16), vo=-3)],
    'all': [B0(sc=(4, 4, 24, 24)), D([(1, 2), (11, 2), (1, 8)], GREEN, n=2, first=3),
            D([(31, 2), (21, 2), (31, 8)], BLUE, n=2, first=3, index=('r6', 16)),
            D([(12, 18), (30, 18), (12, 30)], YELLOW, index=('r3', 32), sc=(14, 20, 10, 6))],
}
RUN_ORDER = ['d2', 'd4', 'i16', 'i32f', 'vo', 'sc', 'vp', 'all']


def index_buffers(draws):
    """Place each (name, bits) index buffer once; returns {(name,bits): va}, {va: words}."""
    va = {}; objs = {}; a = INDEX_AREA
    for d in draws:
        if d['index'] and d['index'] not in va:
            name, bits = d['index']; vals = IB[name]
            if bits == 16:
                vv = vals + [0] * (len(vals) % 2); ws = [vv[i] | vv[i + 1] << 16 for i in range(0, len(vv), 2)]
            else: ws = list(vals)
            va[d['index']] = a; objs[a] = ws; a += 0x100
    return va, objs


def resolve(draws):
    va, ib = index_buffers(draws); out = []
    for d in draws:
        ix = None
        if d['index']:
            ix = {'va': va[d['index']], 'bits': d['index'][1]}
            # index record word 2 = (first + count) x size: buffers hold exactly that many indices
            assert len(IB[d['index'][0]]) == d['first'] + d['count']
        out.append(dict(push=push_of(d['corners'], d['n']), colour=colw(d['colour']), count=d['count'],
                        first=d['first'], index=ix, sc=d['sc'], vp=d['vp'], vo=d['vo']))
    return out, ib


# ------------------------------------------------------------------ expected picture
def expect(draws, vertex_id_adds_first=True):
    """32x32 grid of words, None = edge pixel (not predicted). Later draws overwrite (md06 [meas])."""
    img = [[CLEAR] * 32 for _ in range(32)]; edge = set()
    sc, vp = (0, 0, 32, 32), (0, 0, 32, 32)          # dynamic state persists until the next change [cap11 s4]
    for d in draws:
        if d['index']: ids = [i + d.get('vo', 0) for i in IB[d['index'][0]][d['first']:d['first'] + d['count']]]
        else: ids = [(d['first'] if vertex_id_adds_first else 0) + i for i in range(d['count'])]
        sc = d['sc'] or sc; vp = d.get('vp') or vp
        for t0 in range(0, len(ids), 3):
            tri = []
            for vid in ids[t0:t0 + 3]:
                t = vid // 3; cx, cy = d['corners'][vid % 3]
                ny = cy / 16.0 - 1.0; y = ((ny + 1) * 0.5 + t) / d['n'] * 2 - 1
                X = vp[0] + cx / 32.0 * vp[2]; Y = vp[1] + (y + 1) / 2 * vp[3]   # viewport maps NDC [a0 m0 a1 m1]
                tri.append((X, Y))
            for py in range(32):
                for px in range(32):
                    if not (sc[0] <= px < sc[0] + sc[2] and sc[1] <= py < sc[1] + sc[3]): continue
                    if not (vp[0] <= px < vp[0] + vp[2] and vp[1] <= py < vp[1] + vp[3]): continue   # clipped [cap11 v5]
                    X, Y = px + 0.5, py + 0.5; e = []
                    for i in range(3):
                        (x0, y0), (x1, y1) = tri[i], tri[(i + 1) % 3]
                        L = ((x1 - x0) ** 2 + (y1 - y0) ** 2) ** 0.5
                        e.append(((x1 - x0) * (Y - y0) - (y1 - y0) * (X - x0)) / L)
                    o = 1 if sum(e) > 0 else -1               # orientation (the centre side of the edges)
                    if any(o * v < -1 / 32 for v in e): continue   # clearly outside
                    if all(o * v > 1 / 32 for v in e): img[py][px] = d['colour']; edge.discard((px, py))
                    else: edge.add((px, py))
    return img, edge


def fnv(img):
    h = 0x811c9dc5
    for w in [img[i // 32][i % 32] for i in range(1024)] + [0] * 1024:
        for b in range(4): h = ((h ^ (w >> 8 * b & 0xff)) * 0x01000193) & 0xffffffff
    return h


def write_expect(path, draws):
    img, edge = expect(draws)
    alt = None
    if any(d['first'] and not d['index'] for d in draws):
        alt, aedge = expect(draws, False)
    with open(path, 'w') as f:
        f.write('# rows: letters per colour, ? = edge (not predicted), . = clear\n')
        cols = {CLEAR: '.', RAWTRI_COLOUR: 'R', GREEN: 'G', BLUE: 'B', YELLOW: 'Y', MAGENTA: 'M', WHITE: 'W', RED: 'r',
                rbswap(RAWTRI_COLOUR): 'q'}
        for name, im, ed in (('A', img, edge),) + ((('B', alt, aedge),) if alt else ()):
            f.write('PICTURE %s edges=%d hash=%s\n' % (name, len(ed), '%08x' % fnv(im) if not ed else 'n/a'))
            for y in range(32):
                f.write('ROW %2d %s\n' % (y, ''.join('?' if (x, y) in ed else cols.get(im[y][x], '*') for x in range(32))))
            for y in range(32):
                for x in range(32):
                    if (x, y) not in ed: f.write('PX %s %03x %08x\n' % (name, y * 32 + x, im[y][x]))
    return img, edge, alt


# ------------------------------------------------------------------ build an input
def build(base, name, out):
    spec = SETS[name]; draws, ib = resolve(spec)
    m = mkown.generate(base, linear=True, keep22=False)
    for va in mkown.LIN_DROP + [0xf040010000]:
        b = m.buf[va]; b[2][:] = [0] * len(b[2]); b[3][:] = [None] * len(b[3])
    def clear(a, n):
        b, i = m.find(a); b[2][i:i + n // 4] = [0] * (n // 4); b[3][i:i + n // 4] = [None] * (n // 4)
    clear(CONSTS + 0x170, 0x1000 - 0x170); clear(PDS_DATA, 0x400); clear(STREAM, 0x1000)
    # draw 0's push constants stay the baseline (rawtri checks them, then writes corners and colour itself)
    draws[0]['push'] = [m.find(CONSTS + 4 * i)[0][2][i] for i in range(7)]
    draws[0]['colour'] = [m.find(CONSTS + 0x20 + 4 * i)[0][2][8 + i] for i in range(4)]
    s, objs, info = layout(draws)
    for a, ws in sorted(objs.items()): m.put(a, ws, 'O', 'mkdraws object %#x' % a)
    for a, ws in ib.items(): m.put(a, ws, 'O', 'index buffer')
    m.put(STREAM, s, 'O', 'mkdraws VDM stream')
    m.put(mkown.STATE_RECORD, [info['staterec'][0]], 'O', 'state record: (term+0x10)>>3')
    m.put(mkown.STATE_RECORD + 8, [info['staterec'][1]], 'O', 'state record: term+0x20')
    m.put(info['term'] + 4 * 5, [info['w5']], 'K', 'term word 5 [fit rule]')
    for off, k in ((0x54, 'render'), (0x1d0, 'bg'), (0x1e8, 'eot')): m.c('3D', off, info['off'][k], 'O', k + ' PDS data')
    d = os.path.join(out, name); mkown.write(m, d)
    img, edge, alt = write_expect(os.path.join(d, 'expect.txt'), spec)
    print('%-5s draws %d stream %d words, term %#x w5 %#x, expected: edges %d hash %s%s' % (
        name, len(spec), len(s), info['term'], info['w5'], len(edge), '%08x' % fnv(img) if not edge else 'n/a',
        ' (alternative B: vertex id without firstVertex, hash %08x)' % fnv(alt) if alt else ''))


# ------------------------------------------------------------------ check against captures
CHECK = ['c00_base', 'md00_two', 'md02_i16', 'md03_i32', 'md06_over', 'sc00_static', 'sc01_dyn', 'sc02_top',
         'sc03_odd']
FIT = {'c00_base', 'md00_two', 'md02_i16'}


def check(cap):
    tot = {}
    for n in CHECK:
        p = os.path.join(cap, n + '.va.ta3d')
        if not os.path.exists(p): print('missing', n); continue
        B = texstate.load(p); cfg = texstate.config(os.path.join(cap, n + '.out'))
        idx = int(cfg.get('index', 0)); consts = 0x8000376000 if idx else CONSTS
        nd = int(cfg.get('draws', 1)); sc = tuple(int(x) for x in cfg.get('scissor', '0,0,32,32').split(','))
        draws = []; pp = consts; nop = 0
        for k in range(nd):
            # operands: push constants and colour values (data, not layout); the index VA (vendor allocation)
            push = texstate.rd(B, pp, 7); col = texstate.rd(B, pp + 0x20, 4); nop += 11
            ix = None
            if idx:
                rec = pp + 0x110 + 0x60
                w = texstate.rd(B, rec, 2); ix = {'va': w[0] | w[1] << 32, 'bits': idx}; nop += 2
            draws.append(dict(push=push, colour=col, count=3, first=3 * k if idx and k else 0, index=ix,
                              sc=sc if k == 0 else None))
            # next draw's block start, from our own rule (prev tail + 0x10)
            hdr = H0 if k == 0 else 0x80
            st = pp + 0x110; pp = st + texstate.pad16(texstate.state_bytes(hdr)) + (0x40 if ix else 0x20)
        s, objs, info = layout(draws, consts)
        good = total = 0; bad = []
        got = texstate.rd(B, STREAM, len(s) + 4)
        for i, (a, b) in enumerate(zip(got, s + [0] * 4)):
            total += 1; good += a == b
            if a != b: bad.append('stream+%x got %08x want %08x' % (4 * i, a, b))
        for a, ws in objs.items():
            g = texstate.rd(B, a, len(ws))
            for i, (x, y) in enumerate(zip(g, ws)):
                total += 1; good += x == y
                if x != y: bad.append('%x got %08x want %08x' % (a + 4 * i, x, y))
        g = texstate.rd(B, mkown.STATE_RECORD, 3)
        for x, y in ((g[0], info['staterec'][0]), (g[2], info['staterec'][1])):
            total += 1; good += x == y
            if x != y: bad.append('staterec got %08x want %08x' % (x, y))
        part = 'fit' if n in FIT else 'held-out'
        t = tot.setdefault(part, [0, 0, 0, 0]); t[0] += not bad; t[1] += 1; t[2] += good - nop; t[3] += total - nop
        print('%-12s %-8s draws %d index %2d: %d/%d words (operands %d not counted) %s' % (
            n, part, nd, idx, good - nop, total - nop, nop, 'OK' if not bad else 'MISMATCH ' + '; '.join(bad[:6])))
    for part, t in tot.items(): print('%-8s captures %d/%d words %d/%d' % (part, t[0], t[1], t[2], t[3]))
    return 0 if all(t[0] == t[1] for t in tot.values()) else 1


FIT11 = {'s1_sc2', 's2_sc3', 's3_sc4full', 'v1_vpoff', 'v2_vpq', 'v3_vp2', 'x1_pad16', 'x2_pad32', 'o1_vo3', 'o2_vom2'}


def check11(cap):
    """cap11 (captri11): rebuild stream, states, records of each run from its CONFIG/CONFIG11 lines; push/colour values and
    the index VA are operands. vb=1 runs: the vertex PDS block differs (not modelled) -> only records are compared."""
    import glob
    tot = {}
    for p in sorted(glob.glob(os.path.join(cap, '*.va.ta3d'))):
        n = os.path.basename(p)[:-8]; B = texstate.load(p); cfg = texstate.config(os.path.join(cap, n + '.out'))
        idx = int(cfg.get('index', 0)); vb = cfg.get('vb') == '1'; consts = 0x8000376000 if idx else CONSTS
        nd = int(cfg.get('draws', 1)); vo1 = int(cfg.get('vo1', 0))
        r4_ = lambda k: tuple(int(x) for x in k.split(','))
        draws = []; pp = consts; nop = 0
        for k in range(nd):
            push = texstate.rd(B, pp, 7); col = texstate.rd(B, pp + 0x20, 4); nop += 11
            vp = r4_(cfg['vp%d' % k]) if 'vp%d' % k in cfg else None
            sc = r4_(cfg['sc%d' % k]) if 'sc%d' % k in cfg else None
            if k == 0 and sc is None: sc = tuple(int(x) for x in cfg.get('scissor', '0,0,32,32').split(','))
            hdr = H0 if k == 0 else (0x880 if vp else 0x80); st = pp + 0x110
            ix = None
            if idx:
                w = texstate.rd(B, st + texstate.pad16(texstate.state_bytes(hdr)), 2); ix = {'va': w[0] | w[1] << 32, 'bits': idx}; nop += 2
            vo = ((0 if vb else -3 * k) + vo1) if (idx and k) else 0
            draws.append(dict(push=push, colour=col, count=3, first=3 * k if (idx or vb) and k else 0, index=ix, sc=sc, vp=vp, vo=vo))
            pp = st + texstate.pad16(texstate.state_bytes(hdr)) + (0x40 if ix else 0x20)
        s, objs, info = layout(draws, consts)
        good = total = 0; bad = []
        def cmp(name, got, want):
            nonlocal good, total
            for i, (x, y) in enumerate(zip(got, want)):
                total += 1; good += x == y
                if x != y: bad.append('%s+%x got %08x want %08x' % (name, 4 * i, x, y))
        if not vb:
            cmp('stream', texstate.rd(B, STREAM, len(s) + 4), s + [0] * 4)
            for a, ws in objs.items(): cmp('%x' % a, texstate.rd(B, a, len(ws)), ws)
        else:   # records and states only
            for a, ws in objs.items():
                if a >> 32 == 0x80 and a - consts >= 0x110 and (a - consts) % 0x10 == 0 and len(ws) == 4 and ws != LITS: cmp('%x' % a, texstate.rd(B, a, 4), ws)
            nop = 0
        part = 'fit' if n in FIT11 else 'held-out'
        t = tot.setdefault(part, [0, 0, 0, 0]); t[0] += not bad; t[1] += 1; t[2] += good - (nop if not vb else 0); t[3] += total - (nop if not vb else 0)
        print('%-12s %-8s %d/%d %s' % (n, part, good, total, 'OK' if not bad else 'MISMATCH ' + '; '.join(bad[:5])))
    for part, t in tot.items(): print('%-8s captures %d/%d words %d/%d' % (part, t[0], t[1], t[2], t[3]))


def verify(d, log):
    import re
    t = open(log).read()
    tg = {int(a, 16): int(b, 16) for a, b in re.findall(r'^TGT (\w+) (\w+)$', t, re.M)}
    ex = {}
    for l in open(os.path.join(d, 'expect.txt')):
        if l.startswith('PX '):
            _, nm, a, w = l.split(); ex.setdefault(nm, {})[int(a, 16)] = int(w, 16)
    above = sum(1 for i in tg if i >= 0x400)
    for nm, e in ex.items():
        bad = [i for i, w in e.items() if tg.get(i, 0) != w]
        print('picture %s: predicted %d, bad %d, above 3ff %d %s' % (nm, len(e), len(bad), above,
              ' '.join('%03x:%08x/%08x' % (i, tg.get(i, 0), e[i]) for i in bad[:8])))


# ------------------------------------------------------------------ pipelines and many draws (DRAWS-NOTES 8): layout from smelt-cmd
# The layout comes from smelt-cmd `draws::layout_ext` (examples/draws_objs), so the rules live in one place.
# Pipeline 1 = our second fragment program: a copy of the fragment USC program (read from BASE at run time) at U_FRAG2
# with the source field S (word 0 bits 14, 21, 25 [meas, held-out; ISA-FRAG-NOTES]) of G0 and G2 exchanged (R <-> B),
# and its own 0xed entry ED2 (same PDS programs as entry 0xd1). Its draws show the push colour with R and B exchanged.
RED = 0xff0000ff
U_FRAG2, ED2 = 0xe000249700, 0xd2
SMELT = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..', 'smelt')


def rbswap(c): return (c & 0xff00ff00) | (c >> 16 & 0xff) | (c & 0xff) << 16


def grid(n, cell=4, cols=8):
    out = []
    for k in range(n):
        x, y = (k % cols) * cell, (k // cols % cols) * cell
        out.append([(x, y), (x + cell, y), (x, y + cell)])
    return out


PAL = [GREEN, BLUE, YELLOW, MAGENTA, WHITE]
SETS2 = {
    'p0ctl': [(0, B0()), (0, D([(1, 1), (11, 1), (1, 7)], GREEN))],
    'p1sw': [(0, B0()), (1, D([(1, 1), (11, 1), (1, 7)], BLUE))],
    'p2back': [(0, B0()), (1, D([(1, 1), (11, 1), (1, 7)], BLUE)), (0, D([(31, 1), (21, 1), (31, 7)], BLUE))],
    'n40': [(0, B0())] + [((k + 1) % 2, D(c, PAL[k % 5])) for k, c in enumerate(grid(39))],
    'n200': [(0, B0())] + [((k + 1) % 2, D(c, PAL[k % 5])) for k, c in enumerate(grid(199))],
}


def layout2(draws, pipes):
    lines = ['P ' + ' '.join('%x' % v for v in p) for p in pipes]
    for pi, d in draws:
        lines.append('D %x ' % pi + ' '.join('%x' % v for v in d['push'] + d['colour'] + [d['count'], d['first']]))
    import subprocess
    exe = os.path.join(SMELT, 'target', 'debug', 'examples', 'draws_objs')
    out = subprocess.run([exe], input='\n'.join(lines), capture_output=True, text=True, check=True).stdout
    r = {'O': {}}
    for l in out.splitlines():
        f = l.split()
        if f[0] == 'O': r['O'][int(f[1], 16)] = [int(x, 16) for x in f[2:]]
        else: r[f[0]] = [int(x, 16) for x in f[1:]]
    return r


def build2(base, name, out):
    spec = SETS2[name]
    draws, _ = resolve([d for _, d in spec])
    m = mkown.generate(base, linear=True, keep22=False)
    for va in mkown.LIN_DROP + [0xf040010000]:
        b = m.buf[va]; b[2][:] = [0] * len(b[2]); b[3][:] = [None] * len(b[3])
    def clear(a, n):
        b, i = m.find(a); b[2][i:i + n // 4] = [0] * (n // 4); b[3][i:i + n // 4] = [None] * (n // 4)
    clear(CONSTS + 0x170, 0x1000 - 0x170); clear(PDS_DATA, 0x400); clear(STREAM, 0x1000)
    draws[0]['push'] = [m.find(CONSTS + 4 * i)[0][2][i] for i in range(7)]
    draws[0]['colour'] = [m.find(CONSTS + 0x20 + 4 * i)[0][2][8 + i] for i in range(4)]
    lit = LITS
    P0 = [0x1db0, 0x10001da8, mkown.U_VS, mkown.U_SH, mkown.U_FRAG, mkown.ED_INDEX, 0, 0] + lit
    P1 = [0x1db0, 0x10001da8, mkown.U_VS, mkown.U_SH, U_FRAG2, ED2, 0, 0] + lit
    pipes = [P0, P1] if any(p for p, _ in spec) else [P0]
    r = layout2([(p, d) for (p, _), d in zip(spec, draws)], pipes)
    s = r['S']; term = r['TERM'][0]
    # limits: everything inside the buffers rawtri maps, and inside the areas cleared above or untouched by mkown
    lim = {CONSTS: 0x20000, PDS_DATA: 0x20000, STREAM: 0x20000}
    assert 4 * len(s) + 16 <= lim[STREAM], 'stream too long'
    for a, ws in r['O'].items():
        for va, n in lim.items():
            if va <= a < va + n: assert a + 4 * len(ws) <= va + n, 'object %#x crosses its buffer' % a
        m.find(a); m.find(a + 4 * len(ws) - 4)
    for a, ws in sorted(r['O'].items()): m.put(a, ws, 'O', 'draws_objs object %#x' % a)
    m.put(STREAM, s, 'O', 'draws_objs VDM stream')
    m.put(mkown.STATE_RECORD, [r['SR'][0]], 'O', 'state record: (term+0x10)>>3')
    m.put(mkown.STATE_RECORD + 8, [r['SR'][1]], 'O', 'state record word 2')
    for off, v in zip((0x54, 0x1d0, 0x1e8), r['OFF']): m.c('3D', off, v, 'O', 'render/bg/eot PDS data')
    if len(pipes) > 1:
        fr = [m.find(mkown.U_FRAG + 4 * i)[0][2][m.find(mkown.U_FRAG + 4 * i)[1]] for i in range(15)]
        import mkfpatch
        G, cur, at = [], [], 0
        for i, x in enumerate(fr):
            cur.append(i)
            if x >> 31: G.append(cur); cur = []
        assert [len(g) for g in G] == [2, 3, 2, 3, 4, 1] and [mkfpatch.get_s(fr[g[0]]) for g in G[:4]] == [1, 2, 3, 4], 'fragment program shape'
        f2 = list(fr); f2[G[0][0]] = mkfpatch.set_s(fr[G[0][0]], 3); f2[G[2][0]] = mkfpatch.set_s(fr[G[2][0]], 1)
        m.put(U_FRAG2, f2, 'O', 'our second fragment program: base fragment program with S of G0/G2 exchanged')
        e1, e2 = 0xed00000000 + 16 * mkown.ED_INDEX, 0xed00000000 + 16 * ED2
        ent = [m.find(e1 + 4 * i)[0][2][m.find(e1 + 4 * i)[1]] for i in range(3)]
        m.put(e2, ent, 'O', 'our second 0xed entry (copy of entry %#x)' % mkown.ED_INDEX)
    d = os.path.join(out, name); mkown.write(m, d)
    ex = [dict(dd, colour=rbswap(dd['colour']) if p else dd['colour']) for p, dd in spec]
    img, edge, alt = write_expect(os.path.join(d, 'expect.txt'), ex)
    print('%-6s draws %d pipes %d stream %#x bytes, consts end %#x, term %#x, edges %d hash %s' % (
        name, len(spec), len(pipes), 4 * len(s), term + 0x50, term, len(edge), '%08x' % fnv(img) if not edge else 'n/a'))


def main(a):
    if not a: print(__doc__); return 2
    if a[0] == 'check': return check(a[1])
    if a[0] == 'check11': return check11(a[1])
    if a[0] == 'verify': return verify(a[1], a[2])
    if a[0] == 'build2': build2(a[1], a[3], a[2]); return 0
    base, out, which = a
    for n in (RUN_ORDER if which == 'all-sets' else [which]): build(base, n, out)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
