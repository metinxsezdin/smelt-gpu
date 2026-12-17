#!/usr/bin/env python3
"""Capture batch 9: USC sample-group fields and single-target blend (tile-write) words. One captri9 run each,
vendor Vulkan driver only. TEXTURE-NOTES section 13 (draft in SCRATCH/cap9/notes13.md).

usage: gencap9.py OUTDIR [--spv] [--list]
    OUTDIR/push/tex/<name>/  shaders (+ .spv with --spv, NDK glslc --target-env=vulkan1.1)
    OUTDIR/jobs.txt          "<name> <mode> <captri9 arguments>" (input of sh/runcap.py, unchanged runner)
    OUTDIR/plan.txt          group, mark (BLIND / HELD / fit), question, prediction, expected picture word
    OUTDIR/blind.json        the frozen word-level predictions of the BLIND runs (scored once by tools/sampdec.py)
OUTDIR/push/captri must be captri9 (pvr/captri9.c = captri2.c + option bf=S,D,SA,DA,OP,AOP with blend=7, VkBlendFactor /
VkBlendOp numbers, expect= required). vadump_gfx.so = vadump2, fulllog_gfx.so = cap4's (copies of cap6/push).

Rules: predictions are written BEFORE any run and must not be edited after the captures. BLIND runs carry exact
expected program words (per-draw program 0xe000249680 'pd' or per-pixel program 0xe000249600 'pp'), frozen in
blind.json; sampdec.py scores them once, apart from fit and HELD runs. HELD runs: do not look at them while fitting.
Nothing here was run when written (PHONE-STOP present 2026-12-17).
"""
import json, os, shutil, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE); sys.path.insert(0, os.path.join(HERE, '..', 'tools'))
from gentex import K, TRI_VERT, FRAG_PC, word, bytes_, unorm_hd, sample_word, vary_vert, CLEAR

GLSLC = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/shader-tools/darwin-x86_64/glslc')
HEAD = '#version 450\nlayout(set = 0, binding = 0) uniform sampler2D s;\n'
OUT0 = 'layout(location = 0) out vec4 o;\n'
VIN = 'layout(location = 0) in vec4 v0;\n'


def frag(body, decl=''): return HEAD + decl + OUT0 + 'void main() { %s }\n' % body
def tc(x, y, tw, th): return ((x + 0.5) / tw, (y + 0.5) / th)


R = []


def run(name, group, args, fr, q, p, expect=None, vert=None, mode='va', mark='', blind=None):
    """mark: '' fit, 'HELD', 'BLIND' (blind = {'pd' or 'pp': [group words as hex strings, in program order]})."""
    assert len(R) < 46 and (mark == 'BLIND') == (blind is not None)
    R.append(dict(name=name, group=group, args=args, frag=fr, vert=vert or ('tri.vert', TRI_VERT), expect=expect, mark=mark,
                  mode=mode, q=q, p=p, blind=blind))


G4 = 'tex=1 texw=4 texh=4 pattern=grad'
u0, v0 = tc(1, 2, 4, 4)          # 0.375, 0.625 (k00 of batch 6)


def T(u, v, extra=''): return frag('o = texture(s, vec2(%r, %r))%s;' % (u, v, extra))


# --- S: sample groups ---------------------------------------------------------------------------------------------------
run('s00_ctl', 'S-samp', G4, T(u0, v0), 'control: k00 of batch 6 again', 'pd identical to cap6 k00',
    expect=sample_word(u0, v0, 4, 4), mark='BLIND', blind={'pd': ['3010703e c2400068']})
run('s01_dma2', 'S-samp', G4, T(0.125, 0.875), 'two other non-table constants (both DMA-ed): only the DMA-ed data change',
    'sample group = k00 (register layout unchanged)', expect=sample_word(0.125, 0.875, 4, 4), mark='BLIND', blind={'pd': ['3010703e c2400068']})
run('s02_tabu', 'S-samp', G4, T(0.25, 0.625), 'u a table constant (0.25), v DMA-ed: is c2400d28 (s01/p01) the "u from table" form',
    'w1 = c2400d28 as cap6 s01_magl / p01 (filter is NOT in the group)', expect=sample_word(0.25, 0.625, 4, 4), mark='BLIND',
    blind={'pd': ['3010703e c2400d28']})
run('s03_tabv', 'S-samp', G4, T(0.375, 0.5), 'v a table constant, u DMA-ed', 'w1 low field differs from 068 and d28 (third form) [guess]',
    expect=sample_word(0.375, 0.5, 4, 4))
run('s04_tab2', 'S-samp', G4, T(0.5, 0.5), 'both table constants, one texture at binding 0', 'w1 = c2400928 as x04 (binding 1 there)',
    expect=sample_word(0.5, 0.5, 4, 4), mark='BLIND', blind={'pd': ['3010703e c2400928']})
run('s05_vary', 'S-samp', G4, frag('o = texture(s, v0.xy);', VIN), 'coordinate = varying (DOUTI iterator)',
    'one-word sample b388303e after an a011804c iterate group (b36/t17)', expect=sample_word(u0, v0, 4, 4),
    vert=('tri.vert', vary_vert('vec4(%r, %r, 0.0, 0.0)' % (u0, v0))), mark='BLIND', blind={'pd': ['b388303e']})
run('s06_vary2', 'S-samp', G4, frag('o = texture(s, v0.zw);', VIN), 'varying in .zw: does the one-word form name the component',
    'one-word form, a bit of b388303e changes (iterator component) [guess]', expect=sample_word(u0, v0, 4, 4),
    vert=('tri.vert', vary_vert('vec4(0.0, 0.0, %r, %r)' % (u0, v0))))
run('s07_vcomp', 'S-samp', G4, frag('o = texture(s, v0.xy * 0.5 + 0.25);', VIN), 'computed coordinate (fmad of a varying) in temps',
    'two-word form; w1 low field = a temp register number [guess]', expect=sample_word(u0 * 0.5 + 0.25, v0 * 0.5 + 0.25, 4, 4),
    vert=('tri.vert', vary_vert('vec4(%r, %r, 0.0, 0.0)' % (u0, v0))))
run('s08_vswap', 'S-samp', G4, frag('o = texture(s, v0.yx);', VIN), 'swizzled varying coordinate',
    'two-word form with moves, or one-word form with another component code', expect=sample_word(v0, u0, 4, 4),
    vert=('tri.vert', vary_vert('vec4(%r, %r, 0.0, 0.0)' % (v0, u0))))
run('s09_r', 'S-samp', G4, T(u0, v0, '.rrrr'), 'one component used', 'w0 component mask bits (28/29 of 3010703e) change [guess]',
    expect=(lambda b: word([b[0]] * 4))(bytes_(sample_word(u0, v0, 4, 4))))
run('s10_rg', 'S-samp', G4, frag('o = vec4(texture(s, vec2(%r, %r)).rg, 0.0, 1.0);' % (u0, v0)), 'two components used',
    'w0 = 1410703e as x05/x01 first sample [guess]', expect=(lambda b: word([b[0], b[1], 0, 255]))(bytes_(sample_word(u0, v0, 4, 4))))
run('s11_ba', 'S-samp', G4, frag('o = vec4(texture(s, vec2(%r, %r)).ba, 0.0, 1.0);' % (u0, v0)), 'components b,a only',
    'w0 differs from s10 in the component-select bits', expect=(lambda b: word([b[2], b[3], 0, 255]))(bytes_(sample_word(u0, v0, 4, 4))))
run('s12_off20', 'S-samp', G4, frag('o = textureOffset(s, vec2(%r, %r), ivec2(2, 0));' % (u0, v0)), 'offset (2,0): where the offset value is',
    'third word 800c8100 unchanged (cap6 s15/s16), w1 bit 31 clear', expect=sample_word(u0 + 0.5, v0, 4, 4), mark='BLIND',
    blind={'pd_word3': ['800c8100']})
run('s13_off01', 'S-samp', G4, frag('o = textureOffset(s, vec2(%r, %r), ivec2(0, 1));' % (u0, v0)), 'offset (0,1)',
    'same third word; the offset is a register operand (packed by an ALU/move group before the sample) [inf]',
    expect=sample_word(u0, v0 + 0.25, 4, 4), mark='HELD')
run('s14_lodv', 'S-samp', G4 + ' mipmode=linear', frag('o = textureLod(s, vec2(%r, %r), v0.x);' % (u0, v0), VIN),
    'explicit non-constant LOD (varying 0.0)', 'w0/w1 gain an LOD-mode bit and a third operand (as the bias form 3008303e c2400908)',
    expect=sample_word(u0, v0, 4, 4), vert=('tri.vert', vary_vert('vec4(0.0)')))
run('s15_biasv', 'S-samp', G4, frag('o = texture(s, vec2(%r, %r), v0.x);' % (u0, v0), VIN), 'non-constant bias (varying 0.0)',
    'bias form (s13 shape) with the bias from the iterator', expect=sample_word(u0, v0, 4, 4), vert=('tri.vert', vary_vert('vec4(0.0)')))
run('s16_tex3', 'S-samp', G4 + ' tex2=1', frag('o = vec4(texture(s, vec2(%r, %r)).r, texture(s2, vec2(0.5)).g, texture(s, vec2(0.875, 0.125)).b, 1.0);' % (u0, v0),
    'layout(set = 0, binding = 1) uniform sampler2D s2;\n'), 'three samples, two textures: descriptor pair register per sample',
    'w1 bits 8+ name the descriptor pair (pair 0 vs pair 1) [guess]', expect=None, mark='HELD')
run('s17_rev', 'S-samp', G4 + ' tex2=1', frag('o = vec4(texture(s2, vec2(0.5)).rg, texture(s, vec2(%r, %r)).ba);' % (u0, v0),
    'layout(set = 0, binding = 1) uniform sampler2D s2;\n'), 'two textures sampled in the other order than x01',
    'the two sample groups swap their descriptor field values relative to x01', expect=None)
run('s18_fetchv', 'S-samp', G4, frag('o = texelFetch(s, ivec2(v0.xy), 0);', VIN), 'texelFetch with a varying integer coordinate',
    'b35 form (ca400c28 family, driver sampler 0xfff) with the coordinate from temps', expect=sample_word(u0, v0, 4, 4),
    vert=('tri.vert', vary_vert('vec4(1.0, 2.0, 0.0, 0.0)')))
run('s19_frag', 'S-samp', 'tex=1 texw=8 texh=8 pattern=grad check=tex pos=2', frag('o = texture(s, gl_FragCoord.xy / 64.0);'),
    'gl_FragCoord-derived coordinate (t15 again with captri9)', 'one-word b3a8203e in the per-pixel program as t15', expect=None,
    mark='BLIND', blind={'pp_has': ['b3a8203e']})

# --- B: blend words (single colour target RGBA8, clear 0xff400000) -------------------------------------------------------
SRC = 0xc080ff40
F = {0: 'ZERO', 1: 'ONE', 2: 'SRC_COLOR', 3: 'ONE_MINUS_SRC_COLOR', 4: 'DST_COLOR', 5: 'ONE_MINUS_DST_COLOR', 6: 'SRC_ALPHA',
     7: 'ONE_MINUS_SRC_ALPHA', 8: 'DST_ALPHA', 9: 'ONE_MINUS_DST_ALPHA', 10: 'CONSTANT_COLOR', 11: 'ONE_MINUS_CONSTANT_COLOR',
     12: 'CONSTANT_ALPHA', 13: 'ONE_MINUS_CONSTANT_ALPHA'}
OPS = {0: 'ADD', 1: 'SUBTRACT', 2: 'REVERSE_SUBTRACT', 3: 'MIN', 4: 'MAX'}
KC = (0.25, 0.5, 0.75, 1.0)


def bexpect(bf, src=SRC, dst=CLEAR, wmask=0xf):
    s = [c / 255.0 for c in bytes_(src)]; d = [c / 255.0 for c in bytes_(dst)]

    def fac(f, i):
        return [0, 1, s[i], 1 - s[i], d[i], 1 - d[i], s[3], 1 - s[3], d[3], 1 - d[3], KC[i], 1 - KC[i], KC[3], 1 - KC[3]][f]
    r = []
    for i in range(4):
        sf, df, op = (bf[0], bf[1], bf[4]) if i < 3 else (bf[2], bf[3], bf[5])
        a, b = s[i] * fac(sf, i), d[i] * fac(df, i)
        x = [a + b, a - b, b - a, min(s[i], d[i]), max(s[i], d[i])][op]
        r.append(unorm_hd(min(1.0, max(0.0, x))) if wmask >> i & 1 else bytes_(dst)[i])
    return word(r)


def B(name, bf, q, p, mark='', blind=None, wmask=0xf):
    args = 'blend=7 bf=%s tol=1 colour=0x%08x' % (','.join(map(str, bf)), SRC) + ('' if wmask == 0xf else ' wmask=%d' % wmask)
    desc = 'rgb %s,%s %s; a %s,%s %s' % (F[bf[0]], F[bf[1]], OPS[bf[4]], F[bf[2]], F[bf[3]], OPS[bf[5]])
    run(name, 'B-blend', args, FRAG_PC, q + ' [' + desc + ']', p, expect=bexpect(bf, wmask=wmask), mark=mark, blind=blind)


# blind: blend=7 path reproduces the batch-4/6 words when the factors are the same
B('b00_pm', (1, 7, 1, 7, 0, 0), 'bf path control = cap6 b01 premultiplied', 'pp tile write f4b234aa', mark='BLIND', blind={'pp_has': ['f4b234aa']})
B('b01_add', (1, 1, 1, 1, 0, 0), 'additive = cap4 bl01', 'pp tile write 94b234aa', mark='BLIND', blind={'pp_has': ['94b234aa']})
B('b02_over', (6, 7, 1, 7, 0, 0), 'src-alpha over = cap4 bl00', 'pp tile write 70b234aa 80010032', mark='BLIND',
  blind={'pp_has': ['70b234aa 80010032']})
B('b03_srccol', (2, 3, 1, 0, 0, 0), 'cap6 b04 again', 'pp tile write 103234aa 800100b1', mark='BLIND', blind={'pp_has': ['103234aa 800100b1']})
B('b04_one0', (1, 0, 1, 0, 0, 0), '(ONE, ZERO, ADD) = no blend: does the driver drop the tile read',
  'pp = the no-blend program (800076aa)', mark='BLIND', blind={'pp_has': ['800076aa']})
# dst factor only (src ONE, alpha = rgb factors so the one-word form is kept [fit: 2 words iff alpha factors != rgb factors])
for n, df, mk in (('b05_dsc', 3, ''), ('b06_ddc', 4, ''), ('b07_d1dc', 5, ''), ('b08_dsa', 6, 'HELD'), ('b09_dda', 8, '')):
    B(n, (1, df, 1, df, 0, 0), 'dst factor %s alone (src ONE)' % F[df],
      'one word; only the dst-factor bits (29-30 of f4b2/94b2 and neighbours) change vs b00/b01 [fit 2 points]', mark=mk)
# src factor only (dst ONE)
for n, sf, mk in (('b11_s0', 0, ''), ('b12_ssa', 6, ''), ('b13_sda', 8, ''), ('b14_sdc', 4, 'HELD'), ('b15_scc', 10, '')):
    B(n, (sf, 1, sf, 1, 0, 0), 'src factor %s alone (dst ONE)' % F[sf], 'one word; bits apart from b01 = the src-factor field', mark=mk)
# alpha apart from colour
B('b16_aone', (1, 7, 1, 1, 0, 0), 'alpha dst ONE, rgb as premultiplied', 'two words (alpha factors differ); w2 holds the alpha pair')
B('b17_azero', (1, 7, 0, 1, 0, 0), 'alpha src ZERO dst ONE (keep dst alpha)', 'two words; w2 differs from b16 in the alpha-src bits')
B('b18_asa', (1, 7, 6, 7, 0, 0), 'alpha SRC_ALPHA,1-SA, rgb premultiplied', 'two words', mark='HELD')
# equations (factors ONE, ONE)
for n, op, mk in (('b19_sub', 1, ''), ('b20_rsub', 2, ''), ('b21_min', 3, ''), ('b22_max', 4, 'HELD')):
    B(n, (1, 1, 1, 1, op, op), 'equation %s' % OPS[op], 'one word as b01 with an equation field changed [guess: low bits of 34aa]', mark=mk)
# write masks without blending (b07 of cap6: mask 7 = 849234aa)
for n, m in (('b23_m1', 1), ('b24_m2', 2), ('b25_m4', 4)):
    run(n, 'B-blend', 'wmask=%d colour=0x%08x' % (m, K), FRAG_PC, 'colour write mask %d without blending' % m,
        'one word 8x9234aa family; mask bits next to bit 28/21 [guess]', expect=bexpect((1, 0, 1, 0, 0, 0), src=K, wmask=m))
run('b26_m8', 'B-blend', 'wmask=8 colour=0x%08x' % K, FRAG_PC, 'write mask 8 (alpha only)', 'as b23-b25', expect=bexpect((1, 0, 1, 0, 0, 0), src=K, wmask=8),
    mark='HELD')


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    assert len(R) <= 46 and len({r['name'] for r in R}) == len(R) and sum(r['mark'] == 'BLIND' for r in R) >= 10
    lines = []
    for r in R:
        e = r['expect']
        args = r['args'] + ('' if e is None else ' expect=0x%08x' % e)
        r['full'] = args
        lines.append('%-12s %-8s %-5s %s\n    args: %s\n    Q: %s\n    predict: %s%s' % (
            r['name'], r['group'], r['mark'] or 'fit', 'expect=%08x' % e if e is not None else 'expect=-', args, r['q'], r['p'],
            '\n    BLIND words: ' + json.dumps(r['blind']) if r['blind'] else ''))
    groups = {}
    for r in R: groups[r['group']] = groups.get(r['group'], 0) + 1
    summ = '%d runs: %s; blind %d, held out %d' % (len(R), ', '.join('%s %d' % kv for kv in groups.items()),
                                                    sum(r['mark'] == 'BLIND' for r in R), sum(r['mark'] == 'HELD' for r in R))
    if a[0] == '--list': print('\n'.join(lines)); print(summ); return 0
    out = os.path.abspath(a[0]); spv = '--spv' in a
    td = os.path.join(out, 'push', 'tex'); os.makedirs(td, exist_ok=True); bad = 0
    with open(os.path.join(out, 'jobs.txt'), 'w') as j:
        for r in R:
            d = os.path.join(td, r['name'])
            if os.path.isdir(d): shutil.rmtree(d)
            os.makedirs(d)
            vn, vsrc = r['vert']
            for fn, src, st in ((vn, vsrc, 'vert'), ('tri.frag', r['frag'], 'frag')):
                open(os.path.join(d, fn), 'w').write(src)
                if spv:
                    p = subprocess.run([GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')],
                                       capture_output=True, text=True)
                    if p.returncode: bad += 1; print('COMPILE FAIL', r['name'], fn, p.stderr.strip())
            j.write('%s %s %s dir=tex/%s\n' % (r['name'], r['mode'], r['full'], r['name']))
    bj = os.path.join(out, 'blind.json')
    if not os.path.exists(bj):          # frozen: never rewritten once present
        json.dump({r['name']: r['blind'] for r in R if r['blind']}, open(bj, 'w'), indent=1)
    open(os.path.join(out, 'plan.txt'), 'w').write(__doc__ + '\n' + '\n'.join(lines) + '\n' + summ + '\n')
    print(summ); print('%d compile failures' % bad if spv else 'no SPIR-V (--spv not given)')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
