#!/usr/bin/env python3
"""Batch vs54 (vendor captures, own GLSL only): S = the shape of iOS's most-bound vertex shader (54 % of binds):
gl_Position = u.m * pos (float4, attribute 0), uv = q.xy * so.xy + so.zw (float2 attribute 1, so from a SECOND uniform
buffer or the matrix block), a half4 colour attribute moved to a varying; P = the real #4 vertex shape (u.m * pos with a
half4 or unorm8x4 attribute moved to a noperspective varying, + u.b) and the whole #4 pair.
captri = pvr/captri6.c (vm=1: m = columns (1,0,0,0) (0,1,0,0) (0,0,0.5,0) (0,0,0.25,1): picture = identity, the
transposed walk gives w = 1.125 and a smaller triangle; so = 0.5 0.25 0.125 0.375; b = 0 0 0.125 0; uv attribute 0.25 0.75;
half4 colour 0.75 0.5 0.25 1; unorm8 colour c0 80 40 ff). Every picture is checked.
usage: genvs54.py CAPDIR [--push-from DIR] [--list]
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import RUNS, unorm8, word, Fraction as F
RUNS.clear(); g8.MAXRUNS = 40; g8.BLINDMIN = 7
SO = [F(1, 2), F(1, 4), F(1, 8), F(3, 8)]
UVA = [F(1, 4), F(3, 4)]
UV = [UVA[0] * SO[0] + SO[2], UVA[1] * SO[1] + SO[3]]            # 0.25, 0.5625
HC = [F(3, 4), F(1, 2), F(1, 4), F(1)]
C8 = [F(0xc0, 255), F(0x80, 255), F(0x40, 255), F(1)]
Q2 = [F(56, 128), F(72, 128), F(88, 128), F(104, 128)]
N8 = [F(b, 255) for b in (0x38, 0x48, 0x58, 0x68)]
TEX = [F(48, 255), F(80, 255), F(78, 255), F(1)]                 # grad texel (1, 2) of a 4x4 texture
HD = '#version 450\nlayout(location = 0) in vec4 pos;\nlayout(location = 1) in vec2 q;\n'
CD = 'layout(location = 2) in vec4 c;\n'
UPUSH = 'layout(push_constant) uniform U { mat4 m; vec4 so; vec4 b; } u;\n'
UBO1 = 'layout(set = 0, binding = 3) uniform U { mat4 m; vec4 so; vec4 b; } u;\n'
UBO2 = 'layout(set = 0, binding = 4) uniform U2 { layout(offset = %d) vec4 so; } u2;\n'
OUTS = 'layout(location = 0) out vec2 uv;\nlayout(location = 1) noperspective out mediump vec4 col;\n'
INS = 'layout(location = 0) in vec2 uv;\nlayout(location = 1) noperspective in mediump vec4 col;\n'


def run(n, fam, vert, frag, vals, q, args, blind=False, tol=1):
    for x in vals: assert 0 <= x <= 1, (n, float(x))
    RUNS[n] = dict(fam=fam, blind=blind, args=args, q=q, exp=word([unorm8(x) for x in vals]), tol=tol, vert=vert, frag=frag,
                   comps=[], vals=[float(x) for x in vals])


def frag(body, decl='', off=32):
    return ('#version 450\n' + INS + decl + 'layout(push_constant) uniform P { layout(offset = %d) vec4 c; } p;\n' % off
            + 'layout(location = 0) out vec4 o;\nvoid main() { %s }\n' % body)


def S(n, q, src='u2', off=0, colour=False, order=0, fbody='o = vec4(uv, 0.25, 1.0);', vals=None, fdecl='', blind=False,
      extra='', tol=1):
    so = {'u2': 'u2.so', 'u': 'u.so'}[src]
    decl = HD + (CD if colour else '') + (UPUSH if extra == 'push' else UBO1) + (UBO2 % off if src == 'u2' else '') + OUTS
    a = ['gl_Position = u.m * pos;', 'uv = q * %s.xy + %s.zw;' % (so, so)]
    if colour: a.append('col = c;')
    else: a.append('col = vec4(0.5);')
    if order: a = a[1:] + a[:1]
    vert = decl + 'void main() {\n  ' + '\n  '.join(a) + '\n}\n'
    args = 'vb=1 vcomp=4 vm=1 a2=4' + (' a3=1' if colour else '')
    args += ' vpush=1' if extra == 'push' else ' ubo=%d' % (2 if src == 'u2' else 1) + (' ubo2off=%d' % off if src == 'u2' and off else '')
    if 'texture' in fbody: args += ' tex=1 texw=4 texh=4 pattern=grad'
    fd = fdecl + ('layout(set = 0, binding = 0) uniform sampler2D t;\n' if 'texture' in fbody else '')
    if 'u2.' in fbody: fd += UBO2 % off
    run(n, 'S', vert, frag(fbody, fd, 96 if extra == 'push' else 32), vals or [UV[0], UV[1], F(1, 4), F(1)], q, args, blind, tol)


FULL = 'o = vec4(uv.x, uv.y * col.y, col.z, col.w);'
FV = [UV[0], UV[1] * HC[1], HC[2], HC[3]]
TB = 'o = texture(t, uv, 0.5) * col;'
TV = [a * b for a, b in zip(TEX, HC)]
# 1-5: the 54 % shape
S('s_mt', 'matrix + uv from a second UBO (offset 0), no colour')
S('s_full', 'full shape: + half4 colour to a noperspective varying', colour=True, fbody=FULL, vals=FV)
S('s_same', 'as s_mt, scale/offset in the matrix block at offset 64 (one buffer)', src='u')
S('s_tex', 'full shape, fragment samples a 4x4 texture at uv (lod bias 0.5) times the colour', colour=True, fbody=TB, vals=TV, tol=2)
S('s_off16', 'second UBO, so at offset 16', off=16)
S('s_off48', 'second UBO, so at offset 48', off=48)
S('s_order', 'uv statement before gl_Position', order=1)
S('s_fu2', 'second UBO also read by the fragment', fbody='o = vec4(uv, u2.so.z, 1.0);', vals=[UV[0], UV[1], SO[2], F(1)])
S('s_push', 'matrix and so in push constants', src='u', extra='push')
S('s_fullpush', 'full shape with push constants', src='u', extra='push', colour=True, fbody=FULL, vals=FV)
S('xs_off32', 'second UBO, so at offset 32', off=32, blind=True)
S('xs_fullord', 'full shape, uv first', colour=True, fbody=FULL, vals=FV, order=1, blind=True)
S('xs_samefull', 'full shape, so in the matrix block', src='u', colour=True, fbody=FULL, vals=FV, blind=True)
S('xs_texsame', 'texture shape, so in the matrix block', src='u', colour=True, fbody=TB, vals=TV, tol=2, blind=True)
# ---- P: the real #4 vertex shape and the whole pair
VP = ('#version 450\nlayout(location = 0) in vec4 pos;\nlayout(location = 1) in vec4 q;\n'
      'layout(push_constant) uniform U { mat4 m; vec4 a; vec4 b; } u;\nlayout(location = 0) noperspective out mediump vec4 v;\n'
      'void main() { %s }\n')
FM = ('#version 450\nlayout(location = 0) noperspective in mediump vec4 v;\nlayout(push_constant) uniform P { layout(offset = 96) vec4 c; } p;\n'
      'layout(location = 0) out vec4 o;\nvoid main() { o = v; }\n')
F16 = ('#version 450\n#extension GL_EXT_shader_16bit_storage : require\n#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require\n'
       'layout(location = 0) noperspective in mediump vec4 v;\nlayout(push_constant) uniform P { layout(offset = 96) f16vec4 c; f16vec4 d; } p;\n'
       'layout(location = 0) out mediump vec4 o;\nlayout(location = 1) out mediump vec4 o1;\nlayout(location = 2) out float o2;\n'
       'void main() { o = vec4(v.rgb * float(p.c.x), v.a); o1 = vec4(0.25, 0.5, 0.75, 1.0); o2 = 0.5; }\n')
A = 'gl_Position = u.m * pos;'
MV = 'v = q;'
PA = 'vb=1 vcomp=4 vpush=1 vm=1 '
run('p_h4', 'P', VP % (A + ' ' + MV), FM, Q2, '#4 vertex: u.m*pos + half4 attribute moved', PA + 'a2=2')
run('p_h4o', 'P', VP % (MV + ' ' + A), FM, Q2, '#4 vertex, statements swapped', PA + 'a2=2')
run('p_u8', 'P', VP % (A + ' ' + MV), FM, N8, 'float4 + unorm8x4 moved', PA + 'a2f=37 a2sz=4')
run('p_u8o', 'P', VP % (MV + ' ' + A), FM, N8, 'unorm8x4, statements swapped', PA + 'a2f=37 a2sz=4')
run('p_h4b', 'P', VP % ('gl_Position = u.m * pos + u.b; ' + MV), FM, Q2, 'half4 + u.m*pos + u.b', PA + 'a2=2')
run('p_u8b', 'P', VP % ('gl_Position = u.m * pos + u.b; ' + MV), FM, N8, 'unorm8 + u.m*pos + u.b', PA + 'a2f=37 a2sz=4')
P4 = [Q2[0] / 2, Q2[1] / 2, Q2[2] / 2, Q2[3]]
run('p_pair', 'P', VP % (A + ' ' + MV), F16, P4, 'whole #4 pair: rgb * 16-bit uniform, alpha moved, 2 extra outputs, BGRA8',
    PA + 'a2=2 f16=1 pch=1 natt=3 attfmts=rgba16f,r32f format=bgra8', tol=2)
run('p_pairo', 'P', VP % (MV + ' ' + A), F16, P4, 'whole #4 pair, vertex statements swapped',
    PA + 'a2=2 f16=1 pch=1 natt=3 attfmts=rgba16f,r32f format=bgra8', tol=2)
run('xp_u8bo', 'P', VP % (MV + ' gl_Position = u.m * pos + u.b;'), FM, N8, 'unorm8 + u.b, swapped', PA + 'a2f=37 a2sz=4', blind=True)
run('xp_h4bo', 'P', VP % (MV + ' gl_Position = u.m * pos + u.b;'), FM, Q2, 'half4 + u.b, swapped', PA + 'a2=2', blind=True)
run('xp_pairb', 'P', VP % ('gl_Position = u.m * pos + u.b; ' + MV), F16, P4, 'whole #4 pair with + u.b',
    PA + 'a2=2 f16=1 pch=1 natt=3 attfmts=rgba16f,r32f format=bgra8', blind=True, tol=2)

g8.PRED = """vs54 predictions (written before any run)
S1 the matrix rows of every S/P run are the b_mvp groups (P1 templates with A = S(4c + r), B = R0..R3); the word-2 one-hot
   and the c = 3 bits 5/24 follow H1/P1 as in cap18 (bit 5/24 set in rows 0-2 when another attribute is read).
S2 a second UBO is a second shared-register DMA (its own address in the PDS data), not one longer DMA: s_mt and s_same
   differ in the uniform DMA list, while the USC groups differ only in the S numbers.
S3 uv = q * so.xy + so.zw is two fma groups in the 2490260b affine form (A = S(so), B = R4/R5, C = S(so.zw)).
S4 the half4 colour moved to a noperspective varying: the H1 form (bit 79/80 high half) as cap8 h_*; unorm8x4: unpack
   groups before the output groups.
S5 the fragment p_pair = cap15 b_full with the uniform from 16-bit push data (same USC as the mediump form, section 9).
"""

if __name__ == '__main__':
    sys.argv[0] = 'genvs54'
    sys.exit(g8.main())
