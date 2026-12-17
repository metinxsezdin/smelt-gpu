#!/usr/bin/env python3
"""Capture batch 10: several colour attachments, load/store per attachment, in-place reads (ATTACH-NOTES.md).
One captri4 run each (pvr/captri4.c), vendor Vulkan driver only, vadump2 "va" mode.

usage: gencap10.py OUTDIR [--spv] [--list]
    OUTDIR/push/tex/<name>/  shaders (+ .spv with --spv)       OUTDIR/jobs.txt  runcap.py input
    OUTDIR/plan.txt          question, text prediction, and the frozen feature predictions of tools/attach.py
Predictions are written BEFORE any run and never edited. HELD runs are the blind set: scored once with
`attach.py check OUTDIR/out --held <HELD names>` after the rules are frozen (rules = attach.py at the plan's commit).
Every run changes one thing against a named reference run.
"""
import os, shutil, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE); sys.path.insert(0, os.path.join(HERE, '..', 'tools'))
from gentex import K, TRI_VERT, FRAG_PC, word, bytes_, unorm_hd, CLEAR
import attach

GLSLC = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/shader-tools/darwin-x86_64/glslc')
PC = 'layout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\n'
IN = 'layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput ip;\n'
TY = {'rgba8': 'vec4', 'bgra8': 'vec4', 'rgba16f': 'vec4', 'r32f': 'float'}
R = []


def fbits(x): return struct.unpack('<I', struct.pack('<f', x))[0]


def frag(outs, body, inatt=False):
    """outs: list of (location, glsl type)."""
    s = '#version 450\n' + PC + (IN if inatt else '')
    for loc, t in outs: s += 'layout(location = %d) out %s o%s;\n' % (loc, t, loc or '')
    return s + 'void main() { %s }\n' % body


def run(name, group, args, fr, q, p, expect=None, held=False):
    R.append(dict(name=name, group=group, args=args, frag=fr, expect=expect, held=held, q=q, p=p))


def atts_of(args):
    kv = dict(a.split('=', 1) for a in args.split())
    n = int(kv.get('natt', 1)); af = kv.get('attfmts', '').split(',') if 'attfmts' in kv else []
    f0 = kv.get('fmt0', 'bgra8' if kv.get('format') == 'bgra8' else 'rgba8')
    fm = [f0] + (af + ['rgba8'] * 3)[:n - 1]
    tr = int(kv.get('trmask', '0'), 0) | int(kv.get('stmask', '0'), 0) | ((((1 << n) - 1) & ~1) if kv.get('transient') == '1' else 0)
    ik = int(kv.get('inattk', 0)) if kv.get('inatt') == '1' else None
    return [(i, fm[i], bool(tr >> i & 1)) for i in range(n)], ik


V4 = 'vec4(0.25, 0.5, 0.75, 1.0)'
W4 = word([unorm_hd(x) for x in (0.25, 0.5, 0.75, 1.0)])
IOS = 'natt=3 attfmts=rgba16f,r32f format=bgra8'
O3 = [(0, 'vec4'), (1, 'vec4'), (2, 'float')]
CLB = bytes_(CLEAR)

# --- N: number, order, formats ----------------------------------------------------------------------------------------
run('n01_a01', 'N-fmt', 'natt=2 attfmts=rgba16f colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4')], 'o = p.c; o1 = %s;' % V4),
    'control: cap6 a01 through captri4', 'every program word-identical to cap6 a01', expect=K)
run('n02_2r32', 'N-fmt', 'natt=2 attfmts=r32f readatt=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'float')], 'o = p.c; o1 = 0.75;'),
    'R32F in slot 1 (stored)', 'store group 2 = the R32F words of cap6 slot 2 if the triple follows the format, else new words (unknown)', expect=fbits(0.75))
run('n03_2x8', 'N-fmt', 'natt=2 attfmts=rgba8 readatt=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4')], 'o = p.c; o1 = %s;' % V4),
    'two RGBA8', 'clear DMA 2 words; group 2 words unknown (slot 1, rgba8 never seen)', expect=W4)
run('n04_swap', 'N-fmt', 'natt=3 attfmts=r32f,rgba16f readatt=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'float'), (2, 'vec4')], 'o = p.c; o1 = 0.75; o2 = %s;' % V4),
    'iOS formats, slots 1/2 swapped', 'clear DMA 4, three store groups; per-slot words decide slot vs format', expect=fbits(0.75))
run('n05_f0h', 'N-fmt', 'natt=2 fmt0=rgba16f attfmts=rgba8 readatt=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4')], 'o = %s; o1 = p.c;' % V4),
    'RGBA16F stored as colour 0 (iOS)', 'clear DMA 3; slot-0 store words differ from the RGBA8 ones', expect=K)
run('n06_f0r', 'N-fmt', 'natt=1 fmt0=r32f colour=0x%08x' % K, frag([(0, 'float')], 'o = 0.75;'),
    'R32F as the only target', 'one store group, no wrap, clear DMA 1', expect=fbits(0.75))
run('n07_3x8', 'N-fmt', 'natt=3 attfmts=rgba8,rgba8 readatt=2 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4'), (2, 'vec4')], 'o = %s; o1 = %s; o2 = p.c;' % (V4, V4)),
    'three RGBA8', 'clear DMA 3, three groups, dma2 dest 4', expect=K)
run('n08_ios', 'N-fmt', IOS + ' colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4),
    'control: cap6 a02', 'every program word-identical to cap6 a02', expect=K)
run('n09_2bgra', 'N-fmt', 'natt=2 attfmts=bgra8 readatt=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4')], 'o = %s; o1 = p.c;' % V4),
    'BGRA8 in slot 1', 'clear DMA 2, two groups', expect=K, held=True)
run('n10_3h', 'N-fmt', 'natt=3 attfmts=rgba16f,rgba16f colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4'), (2, 'vec4')], 'o = p.c; o1 = %s; o2 = %s;' % (V4, V4)),
    'two RGBA16F', 'clear DMA 5, three groups', expect=K, held=True)
run('n11_2r32', 'N-fmt', 'natt=2 fmt0=r32f attfmts=r32f readatt=1 colour=0x%08x' % K, frag([(0, 'float'), (1, 'float')], 'o = 0.25; o1 = 0.5;'),
    'two R32F', 'clear DMA 2, two groups', expect=fbits(0.5), held=True)

# --- L: load and store per attachment ---------------------------------------------------------------------------------
run('l01_ld0', 'L-ldst', 'pos=2 ldmask=1 colour=0x%08x' % K, FRAG_PC, 'loadOp LOAD on the only target',
    'one store group; the clear DMA replaced by the reload program (sample groups) as background', expect=K)
run('l02_dc0', 'L-ldst', 'pos=2 dcmask=1 colour=0x%08x' % K, FRAG_PC, 'loadOp DONT_CARE', 'one store group; background without clear words or without a program', expect=K)
run('l03_st1', 'L-ldst', 'natt=2 attfmts=rgba16f stmask=2 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4')], 'o = p.c; o1 = %s;' % V4),
    'storeOp DONT_CARE on c1 (memory bound)', 'end-of-tile = the one-target program (as transient)', expect=K)
run('l04_tr12', 'L-ldst', IOS + ' trmask=6 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4),
    'control: cap6 a06 through trmask', 'word-identical to cap6 a06', expect=K)
run('l05_tr2', 'L-ldst', IOS + ' trmask=4 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4),
    'only c2 memoryless', 'two store groups (c0, c1) with the cap6 words, wrap', expect=K, held=True)
run('l06_tr1', 'L-ldst', IOS + ' trmask=2 readatt=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4),
    'only c1 memoryless', 'two store groups (c0, c2)', expect=fbits(0.75))
run('l07_ld1', 'L-ldst', 'natt=2 attfmts=rgba16f pos=2 ldmask=2 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4')], 'o = p.c; o1 = %s;' % V4),
    'LOAD on c1 only', 'two store groups; background loads c1, clears c0', expect=K, held=True)
run('l08_dc12', 'L-ldst', IOS + ' pos=2 trmask=6 dcmask=6 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4),
    'memoryless + DONT_CARE load (Metal memoryless)', 'clear DMA smaller than 4 or unchanged; one store group', expect=K)
run('l09_st0', 'L-ldst', 'natt=2 attfmts=r32f stmask=1 readatt=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'float')], 'o = p.c; o1 = 0.75;'),
    'c0 not stored, c1 R32F stored', 'one store group, for slot 1', expect=fbits(0.75), held=True)

# --- W: which attachment is written, components ----------------------------------------------------------------------
run('w01_c1only', 'W-write', IOS + ' colour=0x%08x' % K, frag(O3, 'o1 = %s;' % V4), 'only c1 written', 'c0 keeps the clear; one tile write', expect=CLEAR)
run('w02_c0c2', 'W-write', IOS + ' readatt=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o2 = 0.75;'), 'c0 and c2 written', 'two tile writes', expect=fbits(0.75))
run('w03_c0c1', 'W-write', IOS + ' readatt=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s;' % V4), 'c2 not written', 'c2 keeps the clear (0.0)', expect=0, held=True)
run('w04_vec2', 'W-write', 'natt=2 attfmts=rgba16f colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec2')], 'o = p.c; o1 = vec2(0.25, 0.5);'),
    'two components into RGBA16F', 'write word for c1 differs from n01 (fewer components) or not', expect=K)
run('w05_r32v4', 'W-write', IOS + ' readatt=2 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4'), (2, 'vec4')], 'o = p.c; o1 = %s; o2 = vec4(0.75, 0.1, 0.2, 0.3);' % V4),
    'vec4 output into R32F', 'same words as n08 (extra components dropped)', expect=fbits(0.75), held=True)

# --- I: in-place reads ------------------------------------------------------------------------------------------------
half = word([unorm_hd(CLB[i] / 255 * 0.5 + bytes_(K)[i] / 255 * 0.5) for i in range(4)])
run('i01_rep', 'I-read', 'inatt=1 pos=2 tol=1 colour=0x%08x' % K, frag([(0, 'vec4')], 'o = subpassLoad(ip) * 0.5 + p.c * 0.5;', True),
    'control: cap6 i02', 'per-pixel program identical to cap6 i02 (802008ac read)', expect=half)
run('i02_c1h', 'I-read', IOS + ' trmask=6 inatt=1 inattk=1 pos=2 tol=1 colour=0x%08x' % K, frag(O3, 'o = subpassLoad(ip) * 2.0;', True),
    'read memoryless RGBA16F c1, write c0', 'a tile read word new (slot 1, 64-bit): unknown', expect=word([0, 0, unorm_hd(CLB[2] / 255 * 2), 255]))
run('i03_c2r', 'I-read', IOS + ' trmask=6 inatt=1 inattk=2 pos=2 tol=1 colour=0x%08x' % K, frag(O3, 'o = vec4(subpassLoad(ip).r + 0.25, 0.0, 0.0, 1.0);', True),
    'read memoryless R32F c2, write c0', 'tile read 802088ac (as cap6 i04)', expect=word([unorm_hd(0.25), 0, 0, 255]))
run('i04_rmw1', 'I-read', IOS + ' trmask=6 inatt=1 inattk=1 pos=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = subpassLoad(ip) + vec4(0.25);', True),
    'read + add + write of memoryless c1 (iOS shape)', 'tile read, f16 adds, tile writes c0 and c1', expect=K)
run('i05_rmw2', 'I-read', IOS + ' trmask=6 inatt=1 inattk=2 pos=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o2 = subpassLoad(ip).r + 0.5;', True),
    'read + add + write of memoryless c2', 'tile read 802088ac, fadd, write', expect=K)
run('i06_2draw', 'I-read', IOS + ' trmask=6 inatt=1 inattk=1 draws=2 pos=2 pos2=2 tol=1 colour=0x%08x colour2=0xff00ff00' % K,
    frag(O3, 'o = subpassLoad(ip); o1 = p.c;', True), 'draw 2 reads what draw 1 wrote to memoryless c1',
    'two draws, same program, no extra kick; c0 = draw 1 colour', expect=K)
run('i07_c0bgra', 'I-read', IOS + ' trmask=6 inatt=1 inattk=0 pos=2 colour=0x%08x' % K, frag(O3, 'o = subpassLoad(ip).bgra;', True),
    'in-place read of BGRA8 c0 with memoryless c1/c2', 'tile read 802008ac', expect=word([CLB[2], CLB[1], CLB[0], CLB[3]]), held=True)
run('i08_c1st', 'I-read', 'natt=2 attfmts=rgba16f inatt=1 inattk=1 pos=2 tol=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'vec4')], 'o = subpassLoad(ip) * 2.0;', True),
    'read stored RGBA16F c1', 'same read word as i02', expect=word([0, 0, unorm_hd(CLB[2] / 255 * 2), 255]), held=True)
run('i09_c2st', 'I-read', IOS + ' inatt=1 inattk=2 readatt=2 pos=2 colour=0x%08x' % K, frag(O3, 'o2 = subpassLoad(ip).r * 2.0 + 0.5;', True),
    'read + write stored R32F c2', 'tile read 802088ac', expect=fbits(0.5), held=True)
run('i10_2drawr', 'I-read', IOS + ' trmask=6 inatt=1 inattk=2 draws=2 pos=2 pos2=2 tol=1 colour=0x%08x colour2=0xff00ff00' % K,
    frag(O3, 'o = vec4(subpassLoad(ip).r, 0.0, 0.0, 1.0); o2 = p.c.r;', True), 'draw 2 reads draw 1 R32F result',
    'as i06 with c2', expect=word([bytes_(K)[0], 0, 0, 255]), held=True)
run('i11_rmw1b', 'I-read', IOS + ' trmask=6 inatt=1 inattk=1 pos=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = subpassLoad(ip) + vec4(0.5);', True),
    'i04 with another constant', 'i04 words except the constant', expect=K, held=True)


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    lines = []
    for r in R:
        args = r['args'] + ('' if r['expect'] is None else ' expect=0x%08x' % r['expect'])
        r['full'] = args
        at, ik = atts_of(args); pr = attach.predict(at, ik)
        lines.append('%-12s %-8s %s\n    args: %s\n    Q: %s\n    predict: %s\n    features: %s' % (
            r['name'], r['group'], 'HELD' if r['held'] else '    ', args, r['q'], r['p'],
            '; '.join('%s=%s' % (k, attach.fmt(v) if v is not None else 'unknown') for k, v in pr.items())))
    summ = '%d runs, held out (blind) %d: %s' % (len(R), sum(r['held'] for r in R), ','.join(r['name'] for r in R if r['held']))
    if a[0] == '--list': print('\n'.join(lines)); print(summ); return 0
    out = os.path.abspath(a[0]); spv = '--spv' in a
    td = os.path.join(out, 'push', 'tex'); os.makedirs(td, exist_ok=True); bad = 0
    with open(os.path.join(out, 'jobs.txt'), 'w') as j:
        for r in R:
            d = os.path.join(td, r['name'])
            if os.path.isdir(d): shutil.rmtree(d)
            os.makedirs(d)
            for fn, src, st in (('tri.vert', TRI_VERT, 'vert'), ('tri.frag', r['frag'], 'frag')):
                open(os.path.join(d, fn), 'w').write(src)
                if spv:
                    p = subprocess.run([GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')],
                                       capture_output=True, text=True)
                    if p.returncode: bad += 1; print('COMPILE FAIL', r['name'], fn, p.stderr.strip())
            j.write('%s va %s dir=tex/%s\n' % (r['name'], r['full'], r['name']))
    open(os.path.join(out, 'plan.txt'), 'w').write(__doc__ + '\n' + '\n'.join(lines) + '\n' + summ + '\n')
    print(summ); print('%d compile failures' % bad if spv else 'no SPIR-V')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
