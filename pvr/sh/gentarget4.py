#!/usr/bin/env python3
"""Batch cap7: what iOS pipeline #4 needs (IOS-SHADER-NEEDS.md "First target"; notes in pvr/TARGET4-NOTES.md).

usage: gentarget4.py CAPDIR [--push-from DIR] [--list]
    writes CAPDIR/jobs.txt, CAPDIR/push/t4/<name>/{tri_vb.vert,tri.frag}(+.spv, NDK glslc via tools/paths.py),
    CAPDIR/spec.json (per run: family, held-out mark, GLSL, expected pixel) and CAPDIR/pred.txt (predictions,
    written before any run). --push-from copies captri, vadump_gfx.so, fulllog_gfx.so (default CAPDIR/../cap4/push).
    Then: sh/runcap.py CAPDIR --list ; phone: sh/runcap.py CAPDIR --phone /data/local/tmp/smeltcap7 --stop-on-fail ;
    offline: tools/valu.py check CAPDIR.

Our own GLSL look-alikes (not Apple's code). captri as is: vb=1 vcomp=4, so the float4 attribute is pos = (x, y, 0.5, 1)
with x, y in {-0.5, 0, 0.5}; every transform below keeps gl_Position exact (dyadic values), so every run must PASS
(an unexpected FAIL stops the batch). Limits of captri: no half (R16G16B16A16) vertex format, no vertex push range with
vb=1, no shaderFloat16 feature: half is asked for with `mediump` (RelaxedPrecision) only, matrices are literals (they
land in shared registers like uniforms do), the uniform is the fragment push constant c (offset 32, from colour=).

Families: T = vertex temp chains / matrix forms (fragment o = c), V = varying computed in the vertex shader,
F = fragment varying read / multiply (vertex fixed: gl_Position = pos, v = literal vector), P = the #4 look-alike.
`held` = held-out for valu.py (fields are fitted on the other runs of the family only).
"""
import json, math, os, shutil, struct, subprocess, sys
from fractions import Fraction
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tools'))

f32 = lambda x: struct.unpack('<f', struct.pack('<f', x))[0]
f16 = lambda x: struct.unpack('<e', struct.pack('<e', x))[0]
COLOUR = 0xc3965a80                       # push constant c = bytes / 255 (R first): c.x = 128/255, c.y = 90/255
CB = [(COLOUR >> 8 * i) & 255 for i in range(4)]
C = [f32(b / 255) for b in CB]


def unorm8(x, exact=False):
    """ISA-FRAG-NOTES 3.1: ALU result rounded once to f16, clamped, x255, nearest. exact = plain move (no f16)."""
    y = min(Fraction(1), max(Fraction(0), Fraction(x if exact else f16(x))))
    return int(math.floor(y * 255 + Fraction(1, 2)))


def word(b): return sum((v & 255) << 8 * i for i, v in enumerate(b))


VB4 = 'layout(location = 0) in vec4 pos;\n'
PC = 'layout(push_constant) uniform P { layout(offset = 32) %svec4 c; } p;\n'
FOUT = 'layout(location = 0) out %svec4 o;\n'
K = [0.375, 0.625, 0.875, 1.0]           # literal varying (not in the fragment constant table)
KS = 'vec4(0.375, 0.625, 0.875, 1.0)'
R = {}


def add(name, fam, vdecl, vbody, fdecl, fbody, vals, q, held=False, args='vb=1 vcomp=4', move=False):
    """vals: the 4 output floats the fragment computes (None = colour c itself); move: plain copy of a varying."""
    if vals is None: exp, tol = COLOUR, 0
    else:
        a = [unorm8(v, exact=move) for v in vals]
        b = [unorm8(f16(v)) for v in vals]                  # if the operands were rounded to f16 first
        exp, tol = word(a), max(1, max(abs(x - y) for x, y in zip(a, b)))
    R[name] = dict(fam=fam, held=held, args=args, q=q, exp=exp, tol=tol,
                   vert='#version 450\n' + VB4 + vdecl + 'void main() {\n  ' + vbody + '\n}\n',
                   frag='#version 450\n' + fdecl + 'void main() { ' + fbody + ' }\n')


FC = PC % '' + FOUT % ''
GP = 'gl_Position = %s;'
# ---- T: temp chains and matrix forms (fragment: o = c) ---------------------------------------------------------
T = lambda n, body, q, held=False: add(n, 'T', '', body, FC, 'o = p.c;', None, q, held)
T('k01_c2', GP % 'vec4((pos.x + pos.z) - pos.z, pos.yzw)', 'x: add then sub on its result (ALU -> ALU), all sources R')
T('k02_c2y', GP % 'vec4(pos.x, (pos.y + pos.z) - pos.z, pos.zw)', 'k01 on y: lane / temp number moves', held=True)
T('k03_c4', GP % 'vec4(((pos.x + pos.z) + pos.w) - 1.5, pos.yzw)', '3-op chain, last op with a literal 1.5')
T('k04_fma', GP % 'vec4(pos.z * 3.0 + pos.x - 1.5, pos.yzw)', 'fma (contracted) then add with literal 1.5')
T('k05_tab', GP % 'vec4(pos.z * 2.0 + pos.x - 1.0, pos.yzw)', 'k04 with 2.0 / 1.0 (fragment constant table values)')
T('k06_dot4', GP % 'vec4(dot(pos, vec4(1.0, 0.0, 3.0, -1.5)), pos.yzw)', 'dot4 against a literal row (one 0)')
T('k07_dot3', GP % 'vec4(dot(pos.xzw, vec3(1.0, 3.0, -1.5)), pos.yzw)', 'dot3 against a literal row')
MAT = 'mat4(1.0, 0.0, 0.0, 0.0,  0.0, 1.0, 0.0, 0.0,  3.0, -3.0, 0.25, 0.5,  -1.5, 1.5, 0.375, 0.75)'
T('k08_mat', 'const mat4 M = %s; %s' % (MAT, GP % 'M * pos'), 'literal mat4 * pos (column form)')
T('k09_matT', 'const mat4 M = transpose(%s); %s' % (MAT, GP % 'pos * M'), 'same matrix as row form pos * M^T', held=True)
T('k10_prec', 'precise float t = pos.z * 3.0 + pos.x; %s' % (GP % 'vec4(t - 1.5, pos.yzw)'), 'k04 with precise: mul and add apart')
T('k11_neg', GP % 'vec4(pos.x - (pos.z * 3.0 - 1.5), pos.yzw)', 'negated temp as the second operand')
T('k12_cse', 'float t = pos.z * 3.0 - pos.w * 1.5; %s' % (GP % 'vec4(pos.x + t, pos.y - t, pos.z * pos.w, pos.w * pos.w)'),
  'one temp read by two ops, z and w from muls: several live temps')
T('k13_ind', GP % 'vec4(pos.x + (pos.z * 3.0 - 1.5), pos.y + (pos.z * 1.5 - 0.75), pos.z * pos.w, pos.w * pos.w)',
  'four independent chains', held=True)
# ---- V: varying computed in the vertex shader (fragment o = v, a plain move) -----------------------------------
VK1, VK2 = 'vec4(0.75, 0.375, 1.25, 0.625)', 'vec4(-0.125, 0.25, -0.25, 0.375)'
VV = [f32(f32(a * z) + b) for a, z, b in zip((0.75, 0.375, 1.25, 0.625), (0.5, 1.0, 0.5, 1.0), (-0.125, 0.25, -0.25, 0.375))]
for n, qual, fq, q, held in (('k14_v32', '', '', 'smooth highp varying = fma of attribute words and literals', False),
                             ('k15_v16', 'mediump ', '', 'k14 with a mediump varying', False),
                             ('k16_vnp', 'noperspective ', '', 'k14 noperspective', False),
                             ('k17_vnp16', 'noperspective mediump ', '', 'k14 noperspective mediump (the #4 varying)', True)):
    add(n, 'V', 'layout(location = 0) %sout vec4 v;\n' % qual.replace('mediump ', 'mediump ').replace('noperspective mediump', 'noperspective mediump'),
        'v = pos.zwzw * %s + %s; %s' % (VK1, VK2, GP % 'pos'),
        'layout(location = 0) %sin vec4 v;\n' % qual + FOUT % '', 'o = v;', VV, q, held, move=True)
add('k18_vmar', 'V', 'layout(location = 0) out vec4 v;\n',
    'mediump vec4 t = pos.zwzw * %s; v = t + %s; %s' % (VK1, VK2, GP % 'pos'),
    'layout(location = 0) in vec4 v;\n' + FOUT % '', 'o = v;', VV, 'mediump arithmetic in the vertex shader, highp varying', move=True)
# ---- F: fragment side (vertex: gl_Position = pos, v = literal K) -----------------------------------------------
def F(n, qual, fbody, vals, q, held=False, pcq='', oq='', move=False):
    add(n, 'F', 'layout(location = 0) %sout vec4 v;\n' % qual, 'v = %s; %s' % (KS, GP % 'pos'),
        'layout(location = 0) %sin vec4 v;\n' % qual + PC % pcq + FOUT % oq, fbody, vals, q, held, move=move)


F('k20_fnp', 'noperspective ', 'o = v;', K, 'noperspective highp, plain move (b24 is the smooth one)', move=True)
F('k21_f16', 'mediump ', 'o = v;', K, 'smooth mediump, move', move=True)
F('k22_fnp16', 'noperspective mediump ', 'o = v;', K, 'noperspective mediump, move', move=True)
F('k23_flat16', 'flat mediump ', 'o = v;', K, 'flat mediump, move (b25 is flat highp)', move=True)
F('k24_fnpu', 'noperspective ', 'o = v * p.c.x;', [f32(k * C[0]) for k in K], 'noperspective highp times uniform c.x')
F('k25_fnp16u', 'noperspective mediump ', 'o = v * p.c.x;', [f32(k * C[0]) for k in K],
  'noperspective mediump times mediump c.x, mediump output: the #4 fragment', pcq='mediump ', oq='mediump ')
F('k26_fsu', '', 'o = v * p.c.x;', [f32(k * C[0]) for k in K], 'smooth highp times c.x (b27 = v * c, vec4)')
F('k27_fnpuy', 'noperspective ', 'o = v * p.c.y;', [f32(k * C[1]) for k in K], 'k24 with c.y: uniform register field', held=True)
F('k28_fnpk', 'noperspective ', 'o = v * 0.375;', [f32(k * 0.375) for k in K], 'k24 with a literal 0.375 instead of c.x')
F('k29_fnp16uu', 'noperspective mediump ', 'o = v * p.c.x * p.c.y;', [f32(f32(k * C[0]) * C[1]) for k in K],
  'two multiplies, the second on a temp', pcq='mediump ', oq='mediump ')
# ---- P: the #4 look-alike ---------------------------------------------------------------------------------------
add('k30_t4', 'P', 'layout(location = 0) noperspective out mediump vec4 v;\n',
    'const mat4 M = %s; v = %s; %s' % (MAT, KS, GP % 'M * pos'),
    'layout(location = 0) noperspective in mediump vec4 v;\n' + PC % 'mediump ' + FOUT % 'mediump ', 'o = v * p.c.x;',
    [f32(k * C[0]) for k in K], '#4 look-alike: k08 vertex + literal varying, k25 fragment')
add('k31_t4a', 'P', 'layout(location = 1) in vec2 col;\nlayout(location = 0) noperspective out mediump vec4 v;\n',
    'const mat4 M = %s; v = col.xyyx; %s' % (MAT, GP % 'M * pos'),
    'layout(location = 0) noperspective in mediump vec4 v;\n' + PC % 'mediump ' + FOUT % 'mediump ', 'o = v * p.c.x;',
    [f32(k * C[0]) for k in (0.5, 1.0, 1.0, 0.5)], 'k30 with the varying copied from a second attribute (vattr2=1: '
    'the vec2 at offset 8 = pos.zw = (0.5, 1))', held=True, args='vb=1 vcomp=4 vattr2=1')

PRED = """Predictions (written 2026-12-17 before any run). Tags: [fit] rule from existing captures, [guess].
Existing captures mined first (TARGET4-NOTES 1): the vertex ALU groups of v11/v12/o14 (add) fit the fragment float map
A = bits 6,12,20 and C = 14,21,25 with add = A + C (v11: A=R2 off.x, C=R0 pos.x), o14 (A = shared literal S2/S3,
C = R5/R4). Bank (R / S / temp) of an ALU source is not decoded.
P1 [fit]  T runs: every vertex ALU group has word 0 bit 3 = 1 (writes a temp); the output group that reads a result
          has bits 16-17 != 0. k01: two groups, the first add reads R0 and R2 in A/C.
P2 [guess] temp destination: a field of <= 3 bits outside A/B/C; k01 and k02 differ in it only if the allocator
          does not reuse temp 0. Held-out: k02, k09, k13 byte for byte from the fit.
P3 [fit]  k04 -> one fma group + one add group (contraction, ISA-ALU batch 4); k10 (precise) -> mul, add, add.
P4 [guess] k05: 2.0 and 1.0 come from the hardware constant table (no shared DMA word for them); k04: 3.0 and 1.5 are
          shared DMA words (S registers), as vertex literals in output groups.
P5 [guess] k06/k07 (dot) give the same groups as the written-out k04-style chain (mul + fma + fma, or fma + add).
P6 [guess] k08 = 2 chains (x, y) + 2 chains (z, w); k09 gives the same program words as k08 (same SPIR-V math).
P7 [guess] DOUTI: noperspective (k16, k17, k20, k22, k24, k25, k27-k31) has perspective bit 16 = 0 and no W issue;
          smooth keeps the W issue (as b24). flat mediump (k23) = b25 layout.
P8 [guess] mediump varyings (k15, k17, k21, k22): either unchanged from highp (RelaxedPrecision ignored) or a DOUTI
          f16 flag with half the offset units. No pixel difference beyond tol.
P9 [fit]  k24/k25: four fmul groups (bit 7) with A = the varying source, B = the shared register of c.x (one value
          for all four). k27 differs from k24 only in the B field (c.y register = c.x register + 1).
P10 [guess] k25 vs k24: mediump adds no conversion group (the output is rounded to f16 anyway, ISA-FRAG 3.1).
P11 [guess] k30 vertex program = k08's ALU groups + the literal varying output groups; fragment = k25 word for word.
Pictures: every run PASSes (gl_Position is exact; expected words from the f16 model, tol = 1 or the f16-input spread).
"""


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    if '--list' in a:
        for n, v in sorted(R.items()): print('%-12s %s %-5s exp=%08x tol=%d  %s' % (n, v['fam'], 'HELD' if v['held'] else '', v['exp'], v['tol'], v['q']))
        print(len(R), 'runs'); return 0
    cap = os.path.abspath(a[0]); push = os.path.join(cap, 'push')
    src = a[a.index('--push-from') + 1] if '--push-from' in a else os.path.join(os.path.dirname(cap), 'cap4', 'push')
    import paths
    glslc = paths.glslc()
    os.makedirs(os.path.join(push, 't4'), exist_ok=True)
    for x in ('captri', 'vadump_gfx.so', 'fulllog_gfx.so'):
        shutil.copy2(os.path.join(src, x), os.path.join(push, x))
    assert len(R) <= 40
    jobs = ['# cap7 target #4 batch (sh/gentarget4.py); predictions in pred.txt, written before any run']
    bad = 0
    for n, v in sorted(R.items()):
        d = os.path.join(push, 't4', n)
        if os.path.isdir(d): shutil.rmtree(d)
        os.makedirs(d)
        open(os.path.join(d, 'tri_vb.vert'), 'w').write(v['vert'])
        open(os.path.join(d, 'tri.frag'), 'w').write(v['frag'])
        for f, st in (('tri_vb.vert', 'vert'), ('tri.frag', 'frag')):
            r = subprocess.run([glslc, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, f), '-o',
                                os.path.join(d, f + '.spv')], capture_output=True, text=True)
            if r.returncode: bad += 1; print('COMPILE FAIL', n, f, r.stderr.strip())
        jobs.append('%s va %s colour=0x%08x expect=0x%08x tol=%d dir=t4/%s' % (n, v['args'], COLOUR, v['exp'], v['tol'], n))
    open(os.path.join(cap, 'jobs.txt'), 'w').write('\n'.join(jobs) + '\n')
    pred = [PRED, 'Per run: family, held-out, expected pixel word, question']
    pred += ['%s %s %s exp=%08x tol=%d | %s' % (n, v['fam'], 'HELD' if v['held'] else 'fit ', v['exp'], v['tol'], v['q']) for n, v in sorted(R.items())]
    open(os.path.join(cap, 'pred.txt'), 'w').write('\n'.join(pred) + '\n')
    json.dump(R, open(os.path.join(cap, 'spec.json'), 'w'), indent=1)
    print('%d runs written to %s, %d compile failures' % (len(R), cap, bad))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
