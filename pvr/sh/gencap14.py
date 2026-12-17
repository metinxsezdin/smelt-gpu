#!/usr/bin/env python3
"""Capture batch 14: end-of-tile above 4 words per pixel, tile write/read word fields, two reads, n11 and LOAD
(ATTACH-NOTES.md section 8). One captri4 run each (pvr/captri4.c), vendor Vulkan driver only, vadump2 "va" mode.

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


IN2 = 'layout(input_attachment_index = 1, set = 0, binding = 3) uniform subpassInput iq;\n'


def frag(outs, body, inatt=False, two=False):
    """outs: list of (location, glsl type)."""
    s = '#version 450\n' + PC + (IN if inatt else '') + (IN2 if two else '')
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


H = 'fmt0=rgba16f'
NC = ' nocheck=1'
O3 = [(0, 'vec4'), (1, 'vec4'), (2, 'float')]
O3H = [(0, 'vec4'), (1, 'vec4'), (2, 'vec4')]
O2 = [(0, 'vec4'), (1, 'vec4')]
def half(x): return unorm_hd(x)
# --- E: end-of-tile above 4 words (iOS pass with RGBA16F colour 0 first) ----------------------------------------------
run('e01_h_h_r', 'E-eot', H + ' natt=3 attfmts=rgba16f,r32f readatt=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4), '5 words, all stored', 'other end-of-tile form (n10 shape)', expect=fbits(0.75))
run('e02_h_Mh_Mr', 'E-eot', H + ' natt=3 attfmts=rgba16f,r32f trmask=6' + NC + ' colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4), 'iOS: RGBA16F c0 stored, c1 c2 memoryless (5 words)', 'other form with one store group, or plain form')
run('e03_h_Mh', 'E-eot', H + ' natt=2 attfmts=rgba16f trmask=2' + NC + ' colour=0x%08x' % K, frag(O2, 'o = p.c; o1 = %s;' % V4), 'iOS: RGBA16F c0 + memoryless RGBA16F (4 words)', 'plain form, one group')
run('e04_h_Mh_r', 'E-eot', H + ' natt=3 attfmts=rgba16f,r32f trmask=2 readatt=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4), '5 words, c1 memoryless', 'other form, 2 stores', expect=fbits(0.75), held=True)
run('e05_h_r_r', 'E-eot', H + ' natt=3 attfmts=r32f,r32f readatt=1 colour=0x%08x' % K, frag(O3[:1] + [(1, 'float'), (2, 'float')], 'o = p.c; o1 = 0.75; o2 = 0.5;'), '4 words, c0 RGBA16F', 'plain form, 3 groups', expect=fbits(0.75))
run('e06_8_h_h', 'E-eot', 'natt=3 attfmts=rgba16f,rgba16f colour=0x%08x' % K, frag(O3H, 'o = p.c; o1 = %s; o2 = %s;' % (V4, V4)), 'control: cap10 n10', 'identical to n10', expect=K)
run('e07_8_h_Mh', 'E-eot', 'natt=3 attfmts=rgba16f,rgba16f trmask=4 colour=0x%08x' % K, frag(O3H, 'o = p.c; o1 = %s; o2 = %s;' % (V4, V4)), '5 words, stored only 3', 'form follows total words (other) or stored words (plain)', expect=K)
run('e08_r_h_h', 'E-eot', 'natt=3 fmt0=r32f attfmts=rgba16f,rgba16f colour=0x%08x' % K, frag([(0, 'float'), (1, 'vec4'), (2, 'vec4')], 'o = 0.75; o1 = %s; o2 = %s;' % (V4, V4)), '5 words, R32F c0', 'other form', expect=fbits(0.75), held=True)
run('e09_h_h_h', 'E-eot', H + ' natt=3 attfmts=rgba16f,rgba16f' + NC + ' colour=0x%08x' % K, frag(O3H, 'o = p.c; o1 = %s; o2 = %s;' % (V4, V4)), '6 words', 'other form, 3 stores')
run('e10_h_8_h', 'E-eot', H + ' natt=3 attfmts=rgba8,rgba16f readatt=1 colour=0x%08x' % K, frag(O3H, 'o = %s; o1 = p.c; o2 = %s;' % (V4, V4)), '5 words, order h 8 h', 'other form', expect=K, held=True)
run('e11_h_h', 'E-eot', H + ' natt=2 attfmts=rgba16f' + NC + ' colour=0x%08x' % K, frag(O2, 'o = p.c; o1 = %s;' % V4), '4 words, two RGBA16F stored', 'plain form, 2 groups')
run('e12_h_h_8', 'E-eot', H + ' natt=3 attfmts=rgba16f,rgba8 readatt=2 colour=0x%08x' % K, frag(O3H, 'o = %s; o1 = %s; o2 = p.c;' % (V4, V4)), '5 words, order h h 8', 'other form', expect=K, held=True)
run('e13_b_Mh_Mr', 'E-eot', 'natt=3 attfmts=rgba16f,r32f format=bgra8 trmask=6 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4), 'control: iOS BGRA8 shape (cap10 l04)', 'identical to l04', expect=K)
run('e14_8_8_h', 'E-eot', 'natt=3 attfmts=rgba8,rgba16f readatt=1 colour=0x%08x' % K, frag(O3H, 'o = p.c; o1 = %s; o2 = %s;' % (V4, V4)), '4 words, RGBA16F last', 'plain form, 3 groups', expect=W4 if False else word([unorm_hd(x) for x in (0.25, 0.5, 0.75, 1.0)]), held=True)
# --- W: tile write words, one change against w00 ------------------------------------------------------------------------
run('w00_base', 'W-write', 'pos=2 colour=0x%08x' % K, FRAG_PC, 'single RGBA8 from push colour', '800076aa', expect=K)
run('w01_imm', 'W-write', 'pos=2 colour=0xffbf8040', frag([(0, 'vec4')], 'o = vec4(0.25, 0.5, 0.75, 1.0);'), 'all-immediate colour', 'same write word, source S=2', expect=W4)
run('w02_tmp', 'W-write', 'pos=2 tol=1 colour=0x%08x' % K, frag([(0, 'vec4')], 'o = p.c * 0.5;'), 'computed colour (temp register)', 'write from a temp: 8012686a family', expect=word([half(b / 255 * 0.5) for b in bytes_(K)]))
run('w03_h1', 'W-write', H + ' pos=2' + NC + ' colour=0x%08x' % K, FRAG_PC, 'single RGBA16F target', '64-bit write')
run('w04_r1', 'W-write', 'fmt0=r32f pos=2 colour=0x%08x' % K, frag([(0, 'float')], 'o = p.c.r;'), 'single R32F from push', 'as n06', expect=fbits(0x21 / 255))
run('w05_r1t', 'W-write', 'fmt0=r32f pos=2 colour=0x%08x' % K, frag([(0, 'float')], 'o = p.c.r * 0.5;'), 'single R32F computed', 'temp source', expect=fbits(0x21 / 255 * 0.5), held=True)
run('w06_m1', 'W-write', 'pos=2 wmask=1 colour=0x%08x' % K, FRAG_PC, 'write mask R', 'mask field', expect=word([0x21, CLB[1], CLB[2], CLB[3]]))
run('w07_m8', 'W-write', 'pos=2 wmask=8 colour=0x%08x' % K, FRAG_PC, 'write mask A', 'mask field', expect=word([CLB[0], CLB[1], CLB[2], 0xc3]))
run('w08_m3', 'W-write', 'pos=2 wmask=3 colour=0x%08x' % K, FRAG_PC, 'write mask RG', 'mask field', expect=word([0x21, 0x5a, CLB[2], CLB[3]]), held=True)
run('w09_88_c1', 'W-write', 'natt=2 attfmts=rgba8 readatt=1 pos=2 colour=0x%08x' % K, frag(O2, 'o1 = p.c;'), 'only c1 (RGBA8 offset 1)', 'offset field', expect=K)
run('w10_888_c2', 'W-write', 'natt=3 attfmts=rgba8,rgba8 readatt=2 pos=2 colour=0x%08x' % K, frag(O3H, 'o2 = p.c;'), 'only c2 (offset 2)', 'offset field', expect=K)
run('w11_8hr_c1', 'W-write', 'natt=3 attfmts=rgba16f,r32f readatt=0 pos=2 colour=0x%08x' % K, frag(O3, 'o1 = p.c;'), 'only c1 RGBA16F (offset 1, 64-bit)', 'as cap10 w01 (801676aa) for BGRA', expect=CLEAR)
run('w12_88_c0c1', 'W-write', 'natt=2 attfmts=rgba8 readatt=1 pos=2 colour=0x%08x' % K, frag(O2, 'o = %s; o1 = p.c;' % V4), 'both RGBA8, different values', '801276aa (n03)', expect=K)
run('w13_888_c0c2', 'W-write', 'natt=3 attfmts=rgba8,rgba8 readatt=2 pos=2 colour=0x%08x' % K, frag(O3H, 'o = %s; o2 = p.c;' % V4), 'c0 and c2 of three RGBA8', 'mask of written slots', expect=K, held=True)
run('w14_f16', 'W-write', 'pos=2 tol=1 colour=0x%08x' % K, frag([(0, 'vec4')], 'mediump vec4 t = p.c * 0.5; o = t;'), 'computed in mediump (f16)', 'f16 source form', expect=word([half(b / 255 * 0.5) for b in bytes_(K)]))
run('w15_888_c1c2', 'W-write', 'natt=3 attfmts=rgba8,rgba8 readatt=2 pos=2 colour=0x%08x' % K, frag(O3H, 'o1 = %s; o2 = p.c;' % V4), 'c1 and c2 of three RGBA8', 'mask of written slots', expect=K, held=True)
# --- R: tile reads ------------------------------------------------------------------------------------------------------
run('r01_c0cp', 'R-read', 'inatt=1 pos=2 colour=0x%08x' % K, frag([(0, 'vec4')], 'o = subpassLoad(ip);', True), 'read c0, write it back unchanged', 'read 802008ac + write', expect=CLEAR)
run('r02_c0mul', 'R-read', 'inatt=1 pos=2 tol=1 colour=0x%08x' % K, frag([(0, 'vec4')], 'o = subpassLoad(ip) * 0.5;', True), 'read c0, one multiply', 'read word as r01', expect=word([half(b / 255 * 0.5) for b in CLB]))
run('r03_c1cp', 'R-read', 'natt=2 attfmts=rgba16f trmask=2 inatt=1 inattk=1 pos=2 colour=0x%08x' % K, frag(O2, 'o = subpassLoad(ip);', True), 'read memoryless RGBA16F c1 into c0, no ALU', '80204cac', expect=CLEAR)
run('r04_c1rmw', 'R-read', 'natt=2 attfmts=rgba16f trmask=2 inatt=1 inattk=1 pos=2 colour=0x%08x' % K, frag(O2, 'o = p.c; o1 = subpassLoad(ip) * 0.5;', True), 'read c1, write c1', 'read + f16 mul + write', expect=K)
run('r05_c2rmw', 'R-read', 'natt=3 attfmts=rgba16f,r32f trmask=6 inatt=1 inattk=2 pos=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o2 = subpassLoad(ip).r * 0.5;', True), 'read c2 R32F, write c2', 'read c2 (offset 3)', expect=K)
run('r06_c2toc0', 'R-read', 'natt=3 attfmts=rgba16f,r32f trmask=6 inatt=1 inattk=2 pos=2 tol=1 colour=0x%08x' % K, frag(O3, 'o = vec4(subpassLoad(ip).r + 0.5);', True), 'read c2 to c0', 'read c2', expect=word([half(0.5)] * 4))
run('r07_two12', 'R-read', 'natt=3 attfmts=rgba16f,r32f trmask=6 inatt=1 inattk=1 inattk2=2 pos=2 tol=1 colour=0x%08x' % K,
    frag(O3, 'o = subpassLoad(ip) + vec4(subpassLoad(iq).r + 0.25);', True, True), 'two reads (c1, c2) into c0 (iOS)', 'two read words', expect=word([half(0.25), half(0.25), half(CLB[2] / 255 + 0.25), 255]))
run('r08_two01', 'R-read', 'natt=2 attfmts=rgba16f trmask=2 inatt=1 inattk=0 inattk2=1 pos=2 tol=1 colour=0x%08x' % K,
    frag(O2, 'o = subpassLoad(ip) * 0.5 + subpassLoad(iq) * 0.5;', True, True), 'two reads (c0, c1)', 'two read words', expect=word([half(b / 255) for b in CLB]))
run('r09_c18', 'R-read', 'natt=2 attfmts=rgba8 inatt=1 inattk=1 pos=2 colour=0x%08x' % K, frag(O2, 'o = subpassLoad(ip).bgra;', True), 'read RGBA8 at offset 1', 'offset field of the read', expect=word([CLB[2], CLB[1], CLB[0], CLB[3]]))
run('r10_c28', 'R-read', 'natt=3 attfmts=rgba8,rgba8 inatt=1 inattk=2 pos=2 colour=0x%08x' % K, frag(O3H, 'o = subpassLoad(ip).bgra;', True), 'read RGBA8 at offset 2', 'offset field', expect=word([CLB[2], CLB[1], CLB[0], CLB[3]]), held=True)
run('r11_c1r', 'R-read', 'natt=2 attfmts=r32f trmask=2 inatt=1 inattk=1 pos=2 tol=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'float')], 'o = vec4(subpassLoad(ip).r + 0.25);', True), 'read R32F at offset 1', 'offset + 32-bit float', expect=word([half(0.25)] * 4), held=True)
run('r12_two12b', 'R-read', 'natt=3 attfmts=rgba16f,r32f format=bgra8 trmask=6 inatt=1 inattk=1 inattk2=2 pos=2 tol=1 colour=0x%08x' % K,
    frag(O3, 'o = subpassLoad(ip) + vec4(subpassLoad(iq).r + 0.25);', True, True), 'r07 on BGRA8 c0', 'r07 words', expect=word([half(0.25), half(0.25), half(CLB[2] / 255 + 0.25), 255]), held=True)
# --- U/L: unexplained cases -------------------------------------------------------------------------------------------
run('u01_n11', 'U-reload', 'natt=2 fmt0=r32f attfmts=r32f readatt=1 colour=0x%08x' % K, frag([(0, 'float'), (1, 'float')], 'o = 0.25; o1 = 0.5;'), 'control: n11', 'reload 0 sample groups again', expect=fbits(0.5))
run('u02_r8', 'U-reload', 'natt=2 fmt0=r32f attfmts=rgba8 readatt=1 colour=0x%08x' % K, frag([(0, 'float'), (1, 'vec4')], 'o = 0.25; o1 = p.c;'), 'R32F + RGBA8', 'reload groups?', expect=K)
run('u03_rrr', 'U-reload', 'natt=3 fmt0=r32f attfmts=r32f,r32f readatt=2 colour=0x%08x' % K, frag([(0, 'float'), (1, 'float'), (2, 'float')], 'o = 0.25; o1 = 0.5; o2 = 0.75;'), 'three R32F', 'reload groups?', expect=fbits(0.75))
run('u04_8r', 'U-reload', 'natt=2 attfmts=r32f readatt=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'float')], 'o = p.c; o1 = 0.5;'), 'control: n02 (RGBA8 + R32F)', '2 groups', expect=fbits(0.5), held=True)
run('l01_ld0of2', 'L-load', 'natt=2 attfmts=rgba16f pos=2 ldmask=1 colour=0x%08x' % K, frag(O2, 'o = p.c; o1 = %s;' % V4), 'LOAD on c0 of two', 'clear words 1 (LOAD) + 2', expect=K)
run('l02_ld1r', 'L-load', 'natt=2 attfmts=r32f pos=2 ldmask=2 readatt=1 colour=0x%08x' % K, frag([(0, 'vec4'), (1, 'float')], 'o = p.c; o1 = 0.5;'), 'LOAD on R32F c1', 'clear 1 + 1', expect=fbits(0.5))
run('l03_ld2ios', 'L-load', 'natt=3 attfmts=rgba16f,r32f format=bgra8 pos=2 ldmask=4 readatt=2 colour=0x%08x' % K, frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4), 'LOAD on c2 of iOS', '1 + 2 + 1', expect=fbits(0.75))
run('l04_ld01', 'L-load', 'natt=2 attfmts=rgba16f pos=2 ldmask=3 colour=0x%08x' % K, frag(O2, 'o = p.c; o1 = %s;' % V4), 'LOAD on both', '1 + 1', expect=K, held=True)
run('l05_ld1_8', 'L-load', 'natt=2 attfmts=rgba8 pos=2 ldmask=2 readatt=1 colour=0x%08x' % K, frag(O2, 'o = p.c; o1 = %s;' % V4), 'LOAD on RGBA8 c1', '1 + 1', expect=word([unorm_hd(x) for x in (0.25, 0.5, 0.75, 1.0)]), held=True)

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
