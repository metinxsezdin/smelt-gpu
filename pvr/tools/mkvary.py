#!/usr/bin/env python3
"""Interpolated-colour triangle inputs for rawtri / new_host (linear 32x32 RGBA8 target, no copy job): mkown.py's
--linear image plus our vertex program (vertex buffer path), the varying state and our per-pixel program.

usage: mkvary.py BASE VARY_JSON OUTDIR            write OUTDIR/<run>/{tri.cmd, tri_va.bin, labels.txt, expect.txt}
       mkvary.py --compare VARY_JSON CAPDIR        our objects for ref_k20/ref_k24/ref_k27 against the cap7 captures
BASE       scratchpad gfxown/w3 (as mkown.py; only mkown's COPIED ranges are read from it).
VARY_JSON  written by the compiler: SMELT_VARY_OUT=DIR cargo test --offline --test pixel_e2e vary_run_list_out
           (vertex words + literals from compiler/src/vertex.rs, per-pixel words, DOUTI block, 0xed entry and uniform
           DMA from compiler/src/varying.rs). Nothing vendor-made is stored here or in the JSON.
Run them (not done here) with `rawtri --kick c3965a21 0 --nocopy` in the run folder; check the TGT lines against
expect.txt with `mkvary.py --check RUNDIR LOG`.

What changes against mkown --linear (all labelled O unless named K):
- vertex: positions from a vertex buffer = the push-constant corners at CONSTS+0 (stride 8, 2 words, 3 vertices; rawtri
  --kick rewrites them with shift 0, i.e. unchanged), fetch to R0 (vtx.build vb path, VERTEX-NOTES 10.3), our USC
  program at U_VS, literals for S2.. at CONSTS+0x100 by a shared DMA (no shared USC program), vertex PDS hi word 0;
- VDM vertex block header: output count << 19 | a per-count low field [meas table: 4 `08200000`, 5 `08280078`,
  6 `0830006c`, 8 `0840005c` (v22, v23, v26, k14-k31), 12 `08600048`]; low field meaning UNKNOWN (K);
- state: OUTPUT_SEL (st+0x3c) = outputs << 24 | rhw_pres [fit GFXOWN 3.1]; VARYING0 (st+0x40) = 4 for a smooth vec4,
  4 << 16 for no_perspective [meas k20/k24 vs k14/k21, v22]; st+0x14 bit 31 [meas]; st+0x10 = PDS data of the
  uniform DMA program, 0 without one [meas k20 / k24];
- fragment PDS: no per-draw program (the colour DMA + U_FRAG start are gone; U_FRAG stays in memory, unused); with a
  uniform, a DMA-only program at FS_CODE (code `f4001000`, data {CONSTS+0x20+offset, ctrl}); the DOUTI block at
  0x1dc00 (0x1dc80 with a uniform); the 0xed entry; our per-pixel program at U_PIX, its DOUTU hi word (2 move, 4 mul).
"""
import json, os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import mkown, vtx  # noqa: E402
from mkown import CONSTS, PDS, USC, U_VS, U_PIX, P_PIX_DESC, P_FRAG_CODE, ED_INDEX  # noqa: E402

HDR = {4: 0x08200000, 5: 0x08280078, 6: 0x0830006c, 8: 0x0840005c, 12: 0x08600048}   # [meas], see above
CLEAR = 0xff400000
COLOUR = 0xc3965a21                      # rawtri --kick c3965a21: uniform floats = bytes / 255
CORNERS = mkown.CORNERS
ST = CONSTS + 0x110                      # state block (mkown: nl = 1 literal row)
TOL = 1                                  # per byte, every pixel
# Tile write words (per-pixel tail, top byte 0x80, low 6 bits 0x2a) ever run on a LINEAR target. v1_mv_sm (vendor b24
# per-pixel words, word-identical to v22 except the target) locked the 3D stage on its first run (58 ms, 0 of 2048
# words, not even the clear): its `8012686a` write (ATTACH-NOTES: the clear-background/reload form on FBC targets) was
# never run on a linear target, and no vendor capture has a varying program on one. Inputs with any other tile write
# are refused until a separating run or such a capture proves it.
LINEAR_TILE_WRITES = {0x800076aa, 0x8012686a, 0x80126c6a}  # the last two: vendor on linear, cap15 a_sm_lin / a_vu_lin
BG_PIX = [0x04828e0b, 0x80400800, 0x800101dc, 0x800076aa, 0x8000031c]   # mkown's per-pixel program (lin, PASS)


def tile_writes(words): return [w for w in words if w >> 24 == 0x80 and w & 0x3f == 0x2a]


def refuse_unsafe(r):
    bad = [w for w in tile_writes(r['pix']) if w not in LINEAR_TILE_WRITES]
    if bad: return 'tile write %s never run on a linear target (v1_mv_sm locked the 3D stage)' % ' '.join('%08x' % w for w in bad)
    return None


def f32(x): return struct.unpack('<I', struct.pack('<f', x))[0]
def fl(b): return struct.unpack('<f', struct.pack('<I', b))[0]


def f_base():
    """The vtx.build fields mkown.buffers() uses (repeated here, same values)."""
    return dict(w=32, h=32, tris=1, clear_only=False, render_usc=mkown.U_EOR, tiles=0, clear_word=mkown.CLEAR,
                eot_word=0x04001100, vs_usc=U_VS, vs_hi=2, fs_dmas=[(CONSTS + 0x20, 1, 4)], fs_usc=mkown.U_FRAG, fs_hi=2,
                vb=None, sh_dmas=[(CONSTS, 1, 7), (CONSTS + 0x100, 0xa, 4)], sh_usc=mkown.U_SH, state=ST, term=ST + 0x80)


def f_vary(r):
    f = f_base()
    if len(r['literals']) > 4: raise SystemExit('more than 4 literals: the state block would move (not supported)')
    f.update(vb=dict(bindings=[dict(stride=8, addr=CONSTS, size=8 * 3)], attrs=[dict(binding=0, ao=0, n=2)]), vs_hi=0,
             sh_dmas=[(CONSTS + 0x100, 2, len(r['literals']))] if r['literals'] else [], sh_usc=None, vin_words=r['input_words'],
             fs_dmas=[(CONSTS + 0x20 + r['uniform'][0], 0, r['uniform'][1])] if r['uniform'] else None, fs_usc=None)
    return f


def clear(m, a, n):
    b, i = m.find(a)
    for k in range(n): b[2][i + k] = 0; b[3][i + k] = None


def generate(base, r):
    m = mkown.generate(base, linear=True)
    for va in mkown.LIN_DROP + [0xf040010000]:
        b = m.buf[va]; b[2][:] = [0] * len(b[2]); b[3][:] = [None] * len(b[3])
    old = vtx.build(f_base())
    for nm, (a, ws) in old.items(): clear(m, a, len(ws))
    why = refuse_unsafe(r)
    if why: raise SystemExit(r['name'] + ': REFUSED: ' + why)
    bg = r.get('bgfrag', False)
    clear(m, U_VS, 0xcc // 4); clear(m, CONSTS + 0x100, 4)
    clear(m, mkown.U_SH, 0x14 // 4)   # no shared USC program here (the vendor has none either)
    if not bg: clear(m, U_PIX, 0x14 // 4); clear(m, mkown.U_FRAG, 0x3c // 4)   # unreferenced without the per-draw program
    f = f_vary(r)
    if bg: f.update(fs_dmas=[(CONSTS + 0x20, 1, 4)], fs_usc=mkown.U_FRAG, fs_hi=2)
    ob = vtx.build(f)
    for nm in ('code_vs', 'code_sh', 'code_fs'):
        if nm in ob: m.put(ob[nm][0], ob[nm][1], 'O', 'vtx.build ' + nm)
    a, ws = ob['pds_data']
    for i, w in enumerate(ws): m.put(a + 4 * i, [w], 'O', 'vtx.build pds_data')
    # The per-render PDS data blocks move when the draw's blocks change size (no colour DMA here): the 3D command
    # must point at them where vtx.build put them. v1_mv_sm kept mkown's 0x1f070/0x1f080/0x1f090, so the
    # end-of-render program started from a DMA block (USC address 0x3751d0 << 2) and the bg/prbg DMAs read zeros:
    # the 3D lock-up (vendor linear smooth move a_sm_linlog: 0x1f050/0x1f060/0x1f070, the layout vtx.build gives).
    def blk(first, nxt):
        for i in range(len(ws) - 1):
            if ws[i] == first and ws[i + 1] == nxt: return a - PDS + 4 * i
        raise SystemExit('per-render PDS block %08x %08x not found' % (first, nxt))
    m.c('3D', 0x54, blk(0x00092800, 0), 'O', 'per-render PDS data (eor descriptor), as laid out by vtx.build')
    m.c('3D', 0x1d0, blk(0x003751c0, 0x80), 'O', 'bg DMA PDS data, as laid out by vtx.build')
    m.c('3D', 0x1e8, blk(0x003751d0, 0x80), 'O', 'prbg DMA PDS data, as laid out by vtx.build')
    a, ws = ob['stream']; KV = {0x00, 0x04, 0x0c, 0x1c, 0x28, 0x2c, 0x38, 0x3c, 0x44, 0x4c, 0x50, 0x54, 0x5c, 0x68, 0x6c,
                                0x74, 0x7c, 0x84}
    hdr = ws.index(0x08200000)
    if r['outputs'] not in HDR: raise SystemExit('vertex block header for %d outputs not measured' % r['outputs'])
    ws[hdr] = HDR[r['outputs']]
    for i, w in enumerate(ws):
        m.put(a + 4 * i, [w], 'K' if 4 * i in KV else 'O', 'VDM stream +%#x' % (4 * i) + (' vertex block header (count O, low K)' if i == hdr else ''))
    m.put(ob['draw'][0], ob['draw'][1], 'O', 'vtx.build draw')
    m.put(ob['state_pds'][0], ob['state_pds'][1][:1], 'O', 'st+0x10: uniform DMA PDS data (0 = none)')
    a, ws = ob['term']
    for i, w in enumerate(ws): m.put(a + 4 * i, [w], {4: 'K', 5: 'K', 10: 'K', 16: 'K'}.get(i, 'O'), 'vtx.build term +%#x' % (4 * i))
    m.put(U_VS, r['vs'], 'O', 'vertex USC program (compiler vertex.rs)')
    if r['literals']: m.put(CONSTS + 0x100, r['literals'], 'O', 'vertex literals S2.. (compiler vertex.rs)')
    m.put(ST + 0x14, [0x80000000 | ED_INDEX], 'O', 'st+0x14: 0xed index | bit 31 (varyings) [meas]')
    m.put(ST + 0x3c, [r['outputs'] << 24 | 1 << 16], 'O', 'OUTPUT_SEL vtxsize, rhw_pres [fit]')
    m.put(ST + 0x40, [4 << 16 if r['noperspective'] else 4], 'O', 'VARYING0: vec4 smooth 4 / no_perspective 4 << 16 [meas]')
    if not bg:
        m.put(U_PIX, r['pix'], 'O', 'per-pixel USC program (compiler varying.rs; tail words K there)')
        m.put(PDS + P_PIX_DESC + 4, [r['doutu_hi']], 'O', 'per-pixel DOUTU hi word (2 move / 4 mul) [meas]')
    m.put(PDS + r['douti_at'], r['douti'], 'O', 'DOUTI block (compiler varying.rs)')
    e = 0xed00000000 + 16 * ED_INDEX
    m.put(e, r['ie'], 'O', '0xed entry (compiler varying.rs)')
    assert r['ie'][0] == P_PIX_DESC >> 4 and r['ie'][1] in (0, P_FRAG_CODE >> 8)
    return m


def s1_from(r):
    """S1 = v1 with mkown's own fragment side kept (per-draw colour program + BG per-pixel program, both PASS on the
    linear target): only the varying vertex/TA/DOUTI state is new. DOUTI moves to 0x1dc80 behind mkown's fragment code
    at 0x1dc00 (k24 placement); 0xed entry by varying.rs indirect_entry with mkown's 8 DMA data words."""
    s = dict(r, name='s1_v1_bgfrag', bgfrag=True, pix=BG_PIX, uniform=None, douti_at=0x1dc80)
    comps, issues = 4, 2 if r['persp'] else 1
    w2 = 1 | 1 << 8 | (comps + 3) // 4 << 10 | (2 * issues + 3) // 4 << 22 | 8 // 4 << 27
    s['ie'] = [P_PIX_DESC >> 4, P_FRAG_CODE >> 8, w2, 0x1dc80]
    return s


def expect(r):
    """Expected target word per pixel: covered() as rawtri, value at the pixel centre. Vertex attribute = the corner
    (x, y) in clip space, w = 1, so every varying component is affine in the screen and equals its value at the
    centre: ndc = ((px + 0.5) / 16 - 1, (py + 0.5) / 16 - 1) (y down, as the apex (0, -0.5) at row 8 shows)."""
    lit = [fl(x) for x in r['literals']]
    grad = r['name'].find('grad') >= 0
    c = [(COLOUR >> 8 * k & 255) / 255.0 for k in range(4)]
    out = []
    for py in range(32):
        for px in range(32):
            half = (py - 9) // 2 + 1 if 9 <= py <= 23 else 0
            if not (px + half >= 16 and px < 16 + half): out.append(CLEAR); continue
            if r.get('bgfrag'): out.append(COLOUR); continue
            x, y = (px + 0.5) / 16 - 1, (py + 0.5) / 16 - 1
            v = [y, x, 0.25, 1.0] if grad else [0.25, 0.5, 0.75, 1.0]
            if r['uniform']:
                k = r['uniform'][0] // 4
                b = [unorm8_alu(f32r(v[i] * c[k])) for i in range(4)]
            else:
                b = [min(255, max(0, int(min(1.0, max(0.0, f32r(v[i]))) * 255 + 0.5))) for i in range(4)]
            out.append(b[0] | b[1] << 8 | b[2] << 16 | b[3] << 24)
    del lit
    return out


def f32r(x): return fl(f32(x))


def unorm8_alu(x):
    """compiler isel::unorm8_alu: one f16 rounding (nearest even), clamp, x255, round half up [fit 180/180]."""
    import math
    if x == 0: y = 0.0
    else:
        e = max(math.floor(math.log2(abs(x))), -14); ulp = 2.0 ** (e - 10); y = round(x / ulp) * ulp
    return int(min(1.0, max(0.0, y)) * 255 + 0.5)


RUNS = [  # (run, risk, what a failure means)
    ('s1_v1_bgfrag', 'medium: separating run for the v1 lock-up: v1 vertex + VDM/state + DOUTI/0xed, but mkown lin fragment '
     '(colour DMA + per-draw program + BG per-pixel 800076aa); covered pixels = the kick colour',
     'lock-up again = the varying TA/DOUTI/0xed state on the 3D side; PASS = the per-pixel program / 8012686a write on linear'),
    ('v1_mv_sm', 'low: smooth move (b24/k14 form; vertex = v22 shape, vb path, float2 pos); our words for all of it',
     'state/PDS for varyings wrong (N 0: per-pixel program or DOUTI; wrong colour: slots or issue offset)'),
    ('v2_mv_np', 'low: k20 form (no_perspective move, no W issue)', 'D1 or VARYING0 no_perspective wrong'),
    ('v3_mul_np_x', 'low-medium: k24 form (v * c.x), uniform DMA-only fragment PDS program', 'I2 / uniform DMA / st+0x10'),
    ('v4_mv_np_grad', 'medium: varying from attribute registers (vertex move R -> slot 4-7, cap5 o15/o22 only)',
     'interpolation or attribute-to-varying moves'),
    ('v5_mul_np_grad', 'medium: v4 with the multiply', 'f16 model on interpolated values'),
    ('v6_mul_np_y', 'low-medium: k27 form (c.y: DMA offset +4)', 'DMA source offset'),
]


def check(rundir, log):
    """Exit 0 only on PASS. Pixels as mkdraws.py verify: `^TGT idx word$` lines (rawtri --nocopy prints all 1024)."""
    import re
    exp = [int(x.split()[1], 16) for x in open(os.path.join(rundir, 'expect.txt')) if not x.startswith('#')]
    t = open(log, errors='replace').read().replace('\r', '')
    tg = {int(a, 16): int(b, 16) for a, b in re.findall(r'^TGT ([0-9a-fA-F]+) ([0-9a-fA-F]+)$', t, re.M)}
    m = re.search(r'words changed: (\d+) of', t)
    if not tg:
        print('FAIL: no TGT lines in %s%s' % (log, ' (the render wrote nothing: %s words changed)' % m.group(1) if m else ''))
        return 3
    got = [tg.get(i, 0) for i in range(1024)]
    bad = [i for i in range(1024) if any(abs((got[i] >> s & 255) - (exp[i] >> s & 255)) > TOL for s in (0, 8, 16, 24))]
    for i in bad[:10]: print('BAD x=%d y=%d got %08x want %08x' % (i % 32, i // 32, got[i], exp[i]))
    print('%s: %d of 1024 pixels within %d' % ('PASS' if not bad else 'FAIL', 1024 - len(bad), TOL)); return 1 if bad else 0


def compare(js, capdir):
    """Our objects for the cap7 reference pairs, word for word (the addresses are the same in captri and mkown for
    the PDS heap objects; the vertex buffer address differs and is compared as an operand of its own)."""
    import frag_fields as FF
    R = json.load(open(js)); tot = [0, 0]
    for ref, cap in (('ref_k20', 'k20_fnp'), ('ref_k24', 'k24_fnpu'), ('ref_k27', 'k27_fnpuy')):
        r = dict(R[ref], name=ref); B = FF.load_dump(os.path.join(capdir, cap + '.va.ta3d'))
        f = f_vary(r); f['state'] = 0x8000375110; f['term'] = f['state'] + 0x80
        f['vb'] = dict(bindings=[dict(stride=16, addr=0x8000372000, size=0x30)], attrs=[dict(binding=0, ao=0, n=4)])
        f['sh_dmas'] = [(0x8000375100, 2, len(r['literals']))]
        if r['uniform']: f['fs_dmas'] = [(0x8000375020 + r['uniform'][0], 0, r['uniform'][1])]
        ob = vtx.build(f); s = FF.words(B, vtx.STREAM, 64); hdr = [x for i, x in enumerate(s) if s[i + 1:i + 2] == [0x04027e00]]
        du = FF.words(B, 0xda0001db80, 2); st = FF.words(B, 0x8000375110, 0x11)
        import valu
        rows = [('vertex USC', r['vs'], [w for g in valu.vprog(os.path.join(capdir, cap + '.va.ta3d')) for w in g]),
                ('literals', r['literals'], FF.words(B, 0x8000375100, len(r['literals']))),
                ('PDS vertex code', ob['code_vs'][1], FF.words(B, ob['code_vs'][0], len(ob['code_vs'][1]))),
                ('PDS shared code', ob['code_sh'][1], FF.words(B, ob['code_sh'][0], len(ob['code_sh'][1])))]
        if 'code_fs' in ob: rows.append(('PDS uniform DMA code', ob['code_fs'][1], FF.words(B, ob['code_fs'][0], len(ob['code_fs'][1]))))
        a, ws = ob['pds_data']; got = FF.words(B, a, len(ws))
        rows.append(('PDS data (all draw programs; U-start words relocated)', ws, [g if (w >> 16) != 0x9 or g >> 16 != 0x9 else w for w, g in zip(ws, got)]))
        rows += [('VDM vertex block header', [HDR[r['outputs']]], hdr[:1]),
                 ('per-pixel program', r['pix'], FF.words(B, USC + (du[0] << 2), len(r['pix']))), ('DOUTU hi', [r['doutu_hi']], du[1:]),
                 ('DOUTI block', r['douti'], FF.words(B, PDS + r['douti_at'], len(r['douti']))),
                 ('0xed entry', r['ie'], FF.words(B, 0xed00000d10, 4)),
                 ('st+0x10 / +0x14', [ob['state_pds'][1][0], 0x800000d1], st[4:6]),
                 ('OUTPUT_SEL, VARYING0', [r['outputs'] << 24 | 1 << 16, 4 << 16 if r['noperspective'] else 4], st[15:17])]
        for what, ours, got in rows:
            ok = ours == got; tot[0] += ok; tot[1] += 1
            print('%s %-55s %s' % (cap, what, 'IDENTICAL' if ok else 'DIFFERS\n   ours   %s\n   vendor %s' % (
                ' '.join('%08x' % x for x in ours), ' '.join('%08x' % x for x in got or []))))
    print('objects identical: %d of %d' % tuple(tot)); return 0 if tot[0] == tot[1] else 1


def main(a):
    if a[:1] == ['--compare']: return compare(a[1], a[2])
    if a[:1] == ['--check']: return check(a[1], a[2])
    if len(a) != 3: print(__doc__); return 2
    base, js, out = a; R = json.load(open(js))
    R['s1_v1_bgfrag'] = s1_from(R['v1_mv_sm'])
    with open(os.path.join(out, 'RUNS.txt'), 'w') as runs:
        runs.write('# order = lowest risk first; stop at the first surprise. Each: cd RUN && rawtri --kick c3965a21 0 --nocopy > log;\n'
                   '# then mkvary.py --check RUN log (tolerance %d per byte on every pixel)\n' % TOL)
        for k, (name, risk, fail) in enumerate(RUNS, 1):
            r = dict(R[name], name=name); why = refuse_unsafe(r)
            if why:
                runs.write('-  %s | BLOCKED, not written: %s\n' % (name, why)); print(name, 'BLOCKED:', why); continue
            m = generate(base, r); d = os.path.join(out, name)
            mkown.write(m, d); tot = mkown.print_counts(m)
            if tot['?']: raise SystemExit(name + ': unlabelled words')
            e = expect(r)
            with open(os.path.join(d, 'expect.txt'), 'w') as f:
                f.write('# index word (ABGR); covered() pixels from the varying, others the clear word; tolerance %d per byte\n' % TOL)
                for i, w in enumerate(e): f.write('%03x %08x\n' % (i, w))
            cov = sorted({w for w in e if w != CLEAR})
            runs.write('%d %s | risk %s | failure means: %s | covered words: %s\n' % (
                k, name, risk, fail, ' '.join('%08x' % w for w in cov[:3]) + (' ... (%d distinct)' % len(cov) if len(cov) > 3 else '')))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
