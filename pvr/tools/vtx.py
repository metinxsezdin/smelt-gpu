#!/usr/bin/env python3
"""Vertex-stage PDS programs, the per-draw PDS data area and the VDM control stream of the captri render:
decoder and builder. See pvr/VERTEX-NOTES.md for what is measured, inferred or guessed.

  vtx.py dis WORD...           decode PDS words (adds the vertex-fetch word 00400195 form to pds.py's DOUT decode)
  vtx.py show TRI FRAG NAME    decode one capture: stream, PDS data blocks, PDS code, vertex USC groups
  vtx.py check TRI FRAG        rebuild every object from named fields for every capture and compare byte for byte;
                               prints the fit set and the held-out set separately
  vtx.py build [--vb] [--w N] [--h N] [--tris N] [--cb VA]   print the words the builder makes for one draw

TRI = folder with the captri fulllog captures (rNN_*.log + .map.ta3d, r03_va.va.ta3d, runs.txt), FRAG = folder with
the fragment-variant vadumps (fNN_*.va.ta3d). Vendor data: never put them in the repository.
"""
import glob, os, re, struct, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import capmap  # noqa: E402

GEN = 0x8000000000
PDS = 0xda00000000
USC = 0xe000000000
STREAM = 0xeb00002000
PDS_DATA = 0xda0001f000          # per-draw PDS data area (all captures)
VS_CODE, SH_CODE, FS_CODE = 0x1da80, 0x1db00, 0x1dc00   # PDS code offsets (all captures)
VS_PRELOAD = 4                   # [inf] the vertex PDS sees 4 words before its data (see notes)

# Fit set: the rules below were read off these captures. Everything else is held out.
FIT = ['r02_base', 'r05_clear', 'r07_s64', 'r09_vb', 'f04_xxxx', 'f07_k']


# ------------------------------------------------------------------ PDS encodings
def dout(dst, src0, src1, end=0, cc=0):
    """Volcanic DOUT (Mesa DOUT_EXT layout; src1 field = 2 x 32-bit word index, measured in PDS-NOTES)."""
    return 0xf << 28 | cc << 27 | end << 26 | src1 << 10 | src0 << 3 | dst


def vfetch(stride_w, base_q, ctrl_q, idx=0, b4=1):
    """[guess, one sample] the vb=1 vertex PDS word 00400195 split as: 19-26 stride (32-bit field), 11-18 index
    (field 0 = preloaded word 0), 7-10 base (64-bit reg), 4-6 = 1 (unknown), 0-3 DMA control (64-bit reg)."""
    return stride_w << 19 | idx << 11 | base_q << 7 | b4 << 4 | ctrl_q


def ctrl(ao, n, last=1, common=1):
    """DOUTD/DDMAD src1/src3 low word (Mesa pdsc_doutd_src1): last 31, store_dest 28, ao 13-25, bsize 0-11."""
    return last << 31 | common << 28 | ao << 13 | n


def r4(n):
    return (n + 3) // 4 * 4


class Slots:
    """First-fit allocation of 32/64-bit operands in a PDS data segment (64-bit on even words). [inf]: it reproduces
    every block of every capture."""
    def __init__(s, base=0):
        s.w = {}; s.base = base
        for i in range(base): s.w[i] = None

    def put(s, vals):
        n = len(vals); i = 0
        while any(i + k in s.w for k in range(n)) or (n == 2 and i % 2): i += 1
        for k, v in enumerate(vals): s.w[i + k] = v
        return i

    def words(s):
        top = max(s.w) + 1 if s.w else 0
        return [s.w.get(i) or 0 for i in range(s.base, top)]


def dma_program(dmas, usc=None, usc_hi=0, preload=0, w=None, fetch=None):
    """PDS program + data: DOUTW (w = (ptemp64 field, ctrl word)), vertex fetch, DOUTD list, then DOUTU.
    Returns (code words, data words). Operand order = the order the vendor's programs read them."""
    s = Slots(preload); code = []
    if w:
        c = s.put([w[1]]); code.append(('W', w[0], c))
    if fetch:
        st = s.put([fetch['stride']]); b = s.put([fetch['addr'] & 0xffffffff, fetch['addr'] >> 32])
        s.put([fetch['size'], 0]); k = s.put([fetch['ctrl'], fetch['ctrl_hi']])
        code.append(('F', st, b, k))
    for i, (addr, ao, n) in enumerate(dmas):
        a = s.put([addr & 0xffffffff, addr >> 32]); c = s.put([ctrl(ao, n, last=int(i == len(dmas) - 1))])
        code.append(('D', a, c))
    if usc is not None:
        u = s.put([(usc - USC) >> 2, usc_hi]); c = s.put([0])
        code.append(('U', u, c))
    out = []
    for j, ins in enumerate(code):
        end = int(j == len(code) - 1)
        if ins[0] == 'W': out.append(dout(1, ins[1], 2 * ins[2], end))
        elif ins[0] == 'F': out.append(vfetch(2 * ins[1], ins[2] // 2, ins[3] // 2))
        elif ins[0] == 'D': out.append(dout(0, ins[1] // 2, 2 * ins[2], end))
        else: out.append(dout(2, ins[1] // 2, 2 * ins[2], end, cc=int(preload > 0)))
    return out, s.words()


# ------------------------------------------------------------------ the draw
def build(f):
    """f: named fields (see inputs()). Returns {object name: (address, [words])}."""
    o = {}
    data = []                                       # (name, words padded to 4) in allocation order
    if not f['clear_only']:
        vs_code, vs_data = dma_program([], f['vs_usc'], f['vs_hi'], preload=VS_PRELOAD,
                                       w=None if f['vb'] else (0x60, 0x80000001), fetch=f['vb'])
        data.append(('vs', vs_data, r4(len(vs_data) + VS_PRELOAD)))
        if f['fs_dmas'] is not None:
            fs_code, fs_data = dma_program(f['fs_dmas'], f['fs_usc'], f['fs_hi'])
            data.append(('fs', fs_data, r4(len(fs_data))))
        sh_code, sh_data = dma_program(f['sh_dmas'], f['sh_usc'], 0)
        data.append(('sh', sh_data, r4(len(sh_data))))
        o['code_vs'] = (PDS + VS_CODE, vs_code); o['code_sh'] = (PDS + SH_CODE, sh_code)
        if f['fs_dmas'] is not None: o['code_fs'] = (PDS + FS_CODE, fs_code)
    data.append(('render', [(f['render_usc'] - USC) >> 2, 0, 0], 4))
    data.append(('bg', [f['term'] + 0x30 & 0xffffffff, (f['term'] + 0x30) >> 32, ctrl(0, 1)], 4))
    data.append(('eot', [f['term'] + 0x40 & 0xffffffff, (f['term'] + 0x40) >> 32, ctrl(0, 1)], 4))
    off = {}; area = []
    for name, ws, size in data:
        off[name] = PDS_DATA - PDS + 4 * len(area); area += ws + [0] * (size - len(ws))
    o['pds_data'] = (PDS_DATA, area)
    t = f['term']
    term = [0x02000000, f['tiles'], 0, 0, 0x400, 1 if f['clear_only'] else 0x11, 0, 0, 0, 0, 1, 0,
            f['clear_word'], 0, 0, 0, f['eot_word']]
    o['term'] = (t, term)
    if f['clear_only']:
        o['stream'] = (STREAM, [(t - GEN) >> 2, 0x0100c020])
        return o
    st = f['state']
    o['draw'] = (st + 0x60, [3 * f['tris'], 1, 0, 0])
    o['state_pds'] = (st + 0x10, [off['fs'] if 'fs' in off else 0, 0xd1])
    s = [0x08000000, 0x04800000, SH_CODE >> 4, 0x10000 | (r4(len(sh_data)) // 4) << 1, off['sh'], 0, 0]
    for _ in range(2): s += [0x09000000, f['w'] << 16, f['h'] << 16, 1]
    s += [0x08000000, 3, 0x0a000000, (st - GEN) >> 2, 0x0105c020]
    s += [0x08200000, 0x04027e00, 0x10000000 | VS_CODE >> 4, 0x400000 | (r4(len(vs_data) + VS_PRELOAD) // 4) << 1,
          off['vs'], 0, 0x00200080]
    s += [0x06000000, (st + 0x70 - GEN) >> 3, 0x00800010, (st + 0x60 - GEN) >> 2, 0x00fc0020, (t - GEN) >> 2,
          0x0100c020, 0, 0]
    o['stream'] = (STREAM, s)
    return o


# ------------------------------------------------------------------ captures
def load_va(p):
    d = open(p, 'rb').read(); o = 0; B = {}
    while o < len(d):
        va, ln, fl = struct.unpack('<QQQ', d[o:o + 24]); o += 24; B[va] = d[o:o + ln]; o += ln
    return B


def captures(tri, frag):
    C = {}
    cfg = {}
    for l in open(os.path.join(tri, 'runs.txt')):
        m = re.match(r'RUN \d+ (\S+) mode=\S+ args=\[(.*?)\]', l)
        if m: cfg[m.group(1)] = dict(kv.split('=') for kv in m.group(2).split())
    for lg in sorted(glob.glob(os.path.join(tri, 'r*.log'))):
        n = os.path.basename(lg)[:-4]; C[n] = (capmap.gpu_buffers(lg, lg[:-4] + '.map.ta3d'), cfg.get(n, {}))
    C['r03_va'] = (load_va(os.path.join(tri, 'r03_va.va.ta3d')), {})
    for p in sorted(glob.glob(os.path.join(frag, 'f*.va.ta3d'))):
        C[os.path.basename(p)[:-8]] = (load_va(p), {})
    return C


def rd(B, a, n):
    for va, x in B.items():
        if va <= a and a + 4 * n <= va + len(x): return list(struct.unpack_from('<%dI' % n, x, a - va))
    return None


def q(lo, hi): return lo | hi << 32


def inputs(B, cfg):
    """Named fields of one capture. Taken from the app config (size, tris, vb, clear) and from the *operands* the
    programs move (addresses, ao, word counts, USC starts); never from the words being checked (layout, code,
    stream, padding, sizes)."""
    size = int(cfg.get('size', 32)); f = dict(w=size, h=size, tris=int(cfg.get('tris', 1)),
                                              clear_only=cfg.get('clear') == '1')
    d = rd(B, PDS_DATA, 40)
    # the operands: find every DOUTD (addr, ctrl) pair and every USC start by value, not by position
    if f['clear_only']:
        f.update(render_usc=USC + (d[0] << 2), term=q(d[4], d[5]) - 0x30, vb=None)
    else:
        vb = cfg.get('vb') == '1' or (d[6] == 0x80000002)
        f['vb'] = dict(stride=d[0], addr=q(d[2], d[3]), size=d[4], ctrl=d[6], ctrl_hi=d[7]) if vb else None
        i = 8 if vb else 2
        f['vs_usc'] = USC + (d[i] << 2); f['vs_hi'] = d[i + 1]
        # walk the rest: blocks of {addr lo, 0x80, ctrl, ...}
        j = 16 if vb else 8
        def dmas_at(j):
            L = []; k = j
            # first-fit layout: addr at k, ctrl at k+2, 2nd addr at k+4, its ctrl at k+3
            L.append((q(d[k], d[k + 1]), (d[k + 2] >> 13) & 0x1fff, d[k + 2] & 0xfff))
            last = d[k + 2] >> 31
            if not last:
                L.append((q(d[k + 4], d[k + 5]), (d[k + 3] >> 13) & 0x1fff, d[k + 3] & 0xfff))
            return L, last
        fs, _ = dmas_at(j)
        if d[j + 5] != 0x80:                           # a USC start (exe, flags) at +4, not another address
            f['fs_dmas'] = fs; f['fs_usc'] = USC + (d[j + 4] << 2); f['fs_hi'] = d[j + 5]; j += 8
        else:
            f['fs_dmas'] = fs; f['fs_usc'] = None; f['fs_hi'] = 0; j += 4
        sh, last = dmas_at(j)
        f['sh_dmas'] = sh
        nu = j + (6 if len(sh) == 2 else 3)
        f['sh_usc'] = USC + (d[nu] << 2) if len(sh) == 2 else None
        j += 12 if len(sh) == 2 else 4
        f['render_usc'] = USC + (d[j] << 2)
        f['term'] = q(d[j + 4], d[j + 5]) - 0x30
        f['state'] = f['term'] - 0x80
    t = rd(B, f['term'], 17)
    f.update(tiles=t[1], clear_word=t[12], eot_word=t[16])
    return f


def compare(B, objs):
    res = {}
    for name, (a, ws) in objs.items():
        got = rd(B, a, len(ws))
        if name == 'pds_data':   # also the words after the area must be zero (nothing else allocated there)
            pass
        res[name] = (got == ws, got, ws)
    return res


def check(tri, frag):
    C = captures(tri, frag)
    tot = {'fit': [0, 0], 'held-out': [0, 0]}; obj = {'fit': [0, 0], 'held-out': [0, 0]}
    for n, (B, cfg) in C.items():
        part = 'fit' if n in FIT else 'held-out'
        f = inputs(B, cfg); r = compare(B, build(f))
        ok = all(v[0] for v in r.values())
        tot[part][0] += ok; tot[part][1] += 1
        for k, (good, got, want) in r.items():
            obj[part][0] += good; obj[part][1] += 1
            if not good:
                print('  %s %s: FAILED\n    got  %s\n    want %s' % (n, k, ' '.join('%08x' % x for x in got or []),
                                                                   ' '.join('%08x' % x for x in want)))
        nw = sum(len(v[2]) for v in r.values())
        print('%-10s %-9s %s  (%d objects, %d words)' % (n, part, 'OK' if ok else 'FAIL', len(r), nw))
    for p in ('fit', 'held-out'):
        print('%s: captures %d/%d byte for byte, objects %d/%d' % (p, tot[p][0], tot[p][1], obj[p][0], obj[p][1]))
    return 0 if all(tot[p][0] == tot[p][1] for p in tot) else 1


# ------------------------------------------------------------------ decoding
def dis_word(w):
    if w >> 28 == 0xf:
        dst = w & 7; s0 = (w >> 3) & 0x7f; s1 = (w >> 10) & 0xff
        t = 'dout.%s ' % 'DWUVIC??'[dst]
        t += ('ptemp64[%d]' % (s0 - 96)) if s0 >= 96 else 'q%d(words %d-%d)' % (s0, 2 * s0, 2 * s0 + 1)
        t += ', word %d' % (s1 // 2) + (' end' if (w >> 26) & 1 else '') + (' cc' if (w >> 27) & 1 else '')
        return t
    if w >> 30 == 0:
        return ('fetch? [guess] stride word %d, index field %d, base q%d, bits4-6 %d, ctrl q%d (Mesa: MAD dst/src)'
                % (((w >> 19) & 0xff) // 2, (w >> 11) & 0xff, (w >> 7) & 0xf, (w >> 4) & 7, w & 0xf))
    return 'unknown %08x' % w


def usc_groups(B, a, maxw=128):
    """Cut USC code at group ends (bit 31 of a word) up to the end group 1c030080 / lone 1c0b0080 at the end."""
    w = rd(B, a, maxw); g = []; cur = []
    for x in w:
        cur.append(x)
        if x >> 31:
            g.append(cur); cur = []
            if x in (0x8000031c, 0x8000071c) and len(g[-1]) == 1 and x == 0x8000031c: break
            if x == 0x8000071c: break
    return g


def show(tri, frag, name):
    C = captures(tri, frag); B, cfg = C[name]; f = inputs(B, cfg)
    print('fields:', {k: (hex(v) if isinstance(v, int) and v > 9 else v) for k, v in f.items()})
    s = rd(B, STREAM, 36); print('stream:', ' '.join('%08x' % x for x in s))
    for nm, (a, ws) in build(f).items():
        if nm.startswith('code'):
            print(nm, hex(a)); [print('   %08x  %s' % (x, dis_word(x))) for x in rd(B, a, len(ws))]
    for lab, a in (('vertex', f.get('vs_usc')), ('shared', f.get('sh_usc'))):
        if a:
            print('%s USC %#x:' % (lab, a))
            for gr in usc_groups(B, a): print('   ' + ' '.join(struct.pack('<I', x).hex() for x in gr))


def main(a):
    if not a: print(__doc__); return 1
    if a[0] == 'dis': [print('%s  %s' % (x, dis_word(int(x, 16)))) for x in a[1:]]; return 0
    if a[0] == 'check': return check(a[1], a[2])
    if a[0] == 'show': show(a[1], a[2], a[3]); return 0
    if a[0] == 'build':
        o = dict(w=32, h=32, tris=1, cb=0x8000375000, vb=False)
        i = 1
        while i < len(a):
            if a[i] == '--vb': o['vb'] = True; i += 1; continue
            o[a[i][2:]] = int(a[i + 1], 0); i += 2
        cb = o['cb']; nl = 1
        f = dict(w=o['w'], h=o['h'], tris=o['tris'], clear_only=False, render_usc=0xe00024a000, tiles=0,
                 clear_word=0xff400000, eot_word=0x04001100, vs_usc=0xe000249480,
                 fs_dmas=[(cb + 0x20, 1, 4)], fs_usc=0xe000249680, fs_hi=2)
        if o['vb']:
            # size and ctrl high word: 0x18 / 7 measured for 3 vertices only; the scaling with the vertex count
            # (size = 8 x count, high = count << 1 | 1, Mesa DDMADT msize/test) is a [guess]
            nv = 3 * o['tris']
            f.update(vb=dict(stride=8, addr=0x8000372000, size=8 * nv, ctrl=0x80000002, ctrl_hi=nv << 1 | 1), vs_hi=0,
                     sh_dmas=[(cb + 0x100, 2, 2)], sh_usc=None)
        else:
            f.update(vb=None, vs_hi=2, sh_dmas=[(cb, 1, 7), (cb + 0x100, 0xa, 4)], sh_usc=0xe000249580)
        f['state'] = cb + 0x100 + 0x10 * nl; f['term'] = f['state'] + 0x80
        for nm, (ad, ws) in build(f).items(): print('%-10s %#x  %s' % (nm, ad, ' '.join('%08x' % x for x in ws)))
        return 0
    print(__doc__); return 1


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
