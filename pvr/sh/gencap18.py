#!/usr/bin/env python3
"""Batch cap18 items 2-5 (TARGET4-NOTES section 9): 16-bit fragment uniform (two routes), u.m * pos to gl_Position
scheduling test, the fma C register puzzle and a constant in C, packed f16 fields. captri = pvr/captri4.c (f16=, pch=).
Item 1 (two fulllog twins) is the separate job file SP/cap18a. Fit in CAPDIR, blind in CAPDIR/blind.
usage: gencap18.py CAPDIR [--push-from DIR] [--list]
16-bit route S: `f16=1 pch=1`, fragment `f16vec4 c` at offset 32 (storagePushConstant16 + shaderFloat16; captri prints
FEATURES16 and FAILs cleanly if missing: then only the U route has pictures). Route U: `f16=2 pch=1`, `uint c[4]` +
unpackHalf2x16 (no feature needed). The push data are the halves H (captri4.c).
Pictures of the u.m * pos runs are wrong by construction (push matrix not identity): data, not a stop.
"""
import os, random, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import R, S, K, L, LP, f32, vrun, frun, RUNS, Fraction
RUNS.clear(); g8.MAXRUNS = 70; g8.BLINDMIN = 12
H = [0.5, 0.25, 0.75, 0.125, 0.375, 0.625, 0.875, 1.0]
KV = [0.375, 0.625, 0.875, 1.0]
VS = '#version 450\nlayout(location = 0) in vec4 pos;\nlayout(location = 0) noperspective out mediump vec4 v;\nvoid main() { v = vec4(0.375, 0.625, 0.875, 1.0); gl_Position = pos; }\n'
FS16 = ('#version 450\n#extension GL_EXT_shader_16bit_storage : require\n#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require\n'
        'layout(location = 0) noperspective in mediump vec4 v;\nlayout(push_constant) uniform P { layout(offset = 32) f16vec4 c; f16vec4 d; } p;\n'
        'layout(location = 0) out mediump vec4 o;\nvoid main() { %s }\n')
FSU = ('#version 450\nlayout(location = 0) noperspective in mediump vec4 v;\nlayout(push_constant) uniform P { layout(offset = 32) uint w[4]; } p;\n'
       'layout(location = 0) out mediump vec4 o;\nvoid main() { vec2 h0 = unpackHalf2x16(p.w[0]), h1 = unpackHalf2x16(p.w[1]);\n'
       '  mediump vec4 c = vec4(h0, h1); %s }\n')


def h16(n, body16, bodyu, vals, q, blind=False):
    for route, fs, body, args in (('s', FS16, body16, 'f16=1 pch=1'), ('u', FSU, bodyu, 'f16=2 pch=1')):
        frun(n + route, '', vals, q + ' (route %s)' % route, blind)
        RUNS[n + route].update(fam='U', vert=VS, frag=fs % body, args='vb=1 vcomp=4 ' + args)


# ---- item 2: half uniform
h16('u_alone', 'o = vec4(p.c);', 'o = c;', H[:4], 'half uniform alone (c = H0..H3)')
h16('u_mulx', 'o = v * float(p.c.x);', 'o = v * c.x;', [k * H[0] for k in KV], 'varying * c.x (low half of word 0)')
h16('u_muly', 'o = v * float(p.c.y);', 'o = v * c.y;', [k * H[1] for k in KV], 'varying * c.y (high half of word 0)')
h16('u_mulz', 'o = v * float(p.c.z);', 'o = v * c.z;', [k * H[2] for k in KV], 'varying * c.z (low half of word 1)')
h16('u_mix', 'o = vec4(v.xy, v.zw * float(p.c.y));', 'o = vec4(v.xy, v.zw * c.y);', [KV[0], KV[1], KV[2] * H[1], KV[3] * H[1]],
    'moved and multiplied channels mixed')
h16('xu_mulw', 'o = v * float(p.c.w);', 'o = v * c.w;', [k * H[3] for k in KV], 'varying * c.w (high half of word 1)', blind=True)
# ---- item 3: u.m * pos to gl_Position (matrix source R0-R3)
VM = ('#version 450\nlayout(location = 0) in vec4 pos;\n%slayout(push_constant) uniform U { mat4 m; vec4 a; vec4 b; } u;\n'
      'layout(location = 0) noperspective out mediump vec4 v;\n%svoid main() { %s }\n')
FM = ('#version 450\nlayout(location = 0) noperspective in mediump vec4 v;\n%slayout(push_constant) uniform P { layout(offset = 96) vec4 c; } p;\n'
      'layout(location = 0) out vec4 o;\nvoid main() { o = v%s; }\n')
QD = 'layout(location = 1) in vec4 q;\n'


def mvp(n, body, q, extra_out='', qd='', fin='', ffin='', args='vb=1 vcomp=4 vpush=1', blind=False):
    frun(n, '', KV, q, blind, med=False)
    RUNS[n].update(fam='P', vert=VM % (qd, extra_out, body), frag=FM % (fin, ffin), args=args, exp=0, tol=0)


mvp('p_base', 'v = vec4(0.375, 0.625, 0.875, 1.0); gl_Position = u.m * pos;', 'b_mvp again (determinism)')
mvp('p_base2', 'v = vec4(0.375, 0.625, 0.875, 1.0); gl_Position = u.m * pos;', 'b_mvp again, second copy')
mvp('p_nb_q', 'v = q * u.a.x; gl_Position = u.m * pos;', 'neighbour: varying = q * u.a.x', qd=QD, args='vb=1 vcomp=4 vpush=1 a2=1')
mvp('p_nb_z', 'v = vec4(pos.z * 0.75, 0.625, 0.875, 1.0); gl_Position = u.m * pos;', 'neighbour: one mul on pos.z')
mvp('p_nb_qq', 'v = q * q; gl_Position = u.m * pos;', 'neighbour: four muls', qd=QD, args='vb=1 vcomp=4 vpush=1 a2=1')
mvp('p_order', 'v = vec4(0.375, 0.625, 0.875, 1.0); gl_Position = pos * u.m;', 'row form pos * u.m')
mvp('p_mvb', 'v = vec4(0.375, 0.625, 0.875, 1.0); gl_Position = u.m * pos + u.b;', 'affine to gl_Position')
mvp('p_out2', 'v = vec4(0.375, 0.625, 0.875, 1.0); w2 = vec4(0.5, 0.25, 0.75, 0.125); gl_Position = u.m * pos;',
    'second varying added', extra_out='layout(location = 1) noperspective out mediump vec4 w2;\n',
    fin='layout(location = 1) noperspective in mediump vec4 w2;\n', ffin=' * w2')
mvp('p_pfirst', 'gl_Position = u.m * pos; v = vec4(0.375, 0.625, 0.875, 1.0);', 'statement order swapped')
mvp('xp_nb_w', 'v = vec4(0.375, pos.w * 0.5, 0.875, 1.0); gl_Position = u.m * pos;', 'neighbour: one mul on pos.w', blind=True)
mvp('xp_mvq', 'v = q; gl_Position = u.m * pos;', 'neighbour: varying copied from q', qd=QD, args='vb=1 vcomp=4 vpush=1 a2=1', blind=True)
mvp('xp_out2o', 'v = vec4(0.375, 0.625, 0.875, 1.0); w2 = vec4(0.5, 0.25, 0.75, 0.125); gl_Position = pos * u.m;',
    'second varying + row form', extra_out='layout(location = 1) noperspective out mediump vec4 w2;\n',
    fin='layout(location = 1) noperspective in mediump vec4 w2;\n', ffin=' * w2', blind=True)
# ---- item 4: fma C register and constants in C (isolated, as cap13)
PAD = [L(x) for x in LP[1:4]]


def iso(n, e, q, blind=False): vrun(n, 'C', [e] + PAD, q, blind)


for r in ('z', 'q0', 'q1', 'q2', 'q3'):
    iso('c_r%s' % r, ('fma', R('q0' if r != 'q0' else 'q1'), S(3), R(r)), 'isolated fma R*S + R(%s): C register field' % r)
for i, k in enumerate((0.5, 0.25, 0.125, 0.75, 0.0625, 0.1, 0.2)):
    iso('c_k%d' % i, ('fma', R('q1'), S(5), K(k)), 'isolated fma R*S + K %g: constant in C' % k)
iso('xc_rq2', ('fma', R('q3'), S(7), R('q2')), 'blind: fma R7*S7 + R6', blind=True)
iso('xc_rz', ('fma', R('q2'), S(1), R('z')), 'blind: fma R6*S1 + R2', blind=True)
iso('xc_k5', ('fma', R('q2'), S(2), K(0.5)), 'blind: fma R6*S2 + 0.5', blind=True)
iso('xc_k25', ('fma', R('q3'), S(9), K(0.25)), 'blind: fma R7*S9 + 0.25', blind=True)
iso('xc_k125', ('fma', R('q1'), S(3), K(0.125)), 'blind: fma R5*S3 + 0.125', blind=True)
# ---- item 5: packed f16 fields (fragment; vertex v = literal, noperspective mediump)
C = g8.C


def G(n, body, vals, q, blind=False):
    frun(n, body, vals, q, blind); RUNS[n]['fam'] = 'G'


G('g_mxy', 'o = v * p.c.y;', [f32(k * C[1]) for k in KV], 'k25 with c.y (control: = f_cy)')
G('g_m4', 'o = v * 4.0 * 0.125;', [k * 0.5 for k in KV], 'two table constants')
G('g_m25', 'o = v * 0.25;', [k * 0.25 for k in KV], 'table 0.25')
G('g_m75', 'o = v * 0.75;', [k * 0.75 for k in KV], 'table 0.75')
G('g_swz', 'o = v.yxwz * p.c.x;', [f32(k * C[0]) for k in (KV[1], KV[0], KV[3], KV[2])], 'swizzle yxwz')
G('g_swz2', 'o = v.zwxy * p.c.x;', [f32(k * C[0]) for k in (KV[2], KV[3], KV[0], KV[1])], 'swizzle zwxy')
G('g_addc', 'o = v * 0.5 + p.c.x * 0.25;', [f32(k * 0.5 + f32(C[0] * 0.25)) for k in KV], 'mad with a temp')
G('g_neg', 'o = p.c.x - v * 0.5;', [max(0.0, f32(C[0] - k * 0.5)) for k in KV], 'negated product')
G('xg_m125', 'o = v * 0.125;', [k * 0.125 for k in KV], 'table 0.125', blind=True)
G('xg_swz3', 'o = v.wzyx * p.c.y;', [f32(k * C[1]) for k in KV[::-1]], 'swizzle wzyx, c.y', blind=True)

g8.PRED = """cap18 predictions (written before any run)
U1 route s: FEATURES16 printed; if storagePushConstant16 = 0 every s run FAILs cleanly (data). Route u: the driver/compiler
   converts in the shared program or the fragment start; u_mul* fragment USC = k25 form with only the uniform load changed.
U2 c.x / c.y / c.z / c.w differ only in the uniform DMA (as k27/f_cy), not in USC.
P1 p_base = p_base2 = cap15 b_mvp word for word (determinism).
P2 bit 5 (word 0) of the c = 3 group and the optional word 2 of the c = 2 group change with neighbours/order only;
   both variants are valid (the picture is wrong by construction anyway; check: no fault, same output slots).
C1 isolated fma R*S + R: C field = attribute register (R2..R7); cap13 i16/i19 (field 5 for R6) were operand-swapped.
C2 a table constant in C keeps its fragment index in C (0.5 -> 2, 0.25 -> 6, 0.125 -> 9, 0.75 -> 13).
G1 v*K for table K: one combined group `1c12286a ...` as f_k5; swizzles move the B register field only.
"""

if __name__ == '__main__':
    sys.argv[0] = 'gencap18'
    sys.exit(g8.main())
