#!/usr/bin/env python3
"""Batch iw20 (vendor captures, own GLSL only): integer bit ops on two full 32-bit operands (RGBA32_UINT attribute, words
68584838 40302010 08070605 44332211), results used at full width (v = float(r) / 2^32); uint <-> float conversions; 16-bit
loads from a uniform buffer (needs captri6 f16=1, which now also enables uniformAndStorageBuffer16BitAccess).
usage: geninti.py CAPDIR [--push-from DIR] [--list]
"""
import os, sys, struct
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import RUNS, FMOVE, VH, unorm8, word, Fraction as F
RUNS.clear(); g8.MAXRUNS = 20; g8.BLINDMIN = 6
H = F(1, 4)
X, Y, Z, W = 0x68584838, 0x40302010, 0x08070605, 0x44332211
M = 0xffffffff
A32 = 'vb=1 vcomp=4 a2f=107 a2sz=16'


def f32(r): return struct.unpack('<f', struct.pack('<f', float(r)))[0]


def run(n, vert, val, q, args, blind=False):
    assert 1 / 64 <= val <= 63 / 64, (n, val)
    RUNS[n] = dict(fam='W', blind=blind, args=args, q=q, exp=word([unorm8(F(val)), unorm8(H), unorm8(H), unorm8(H)]), tol=1,
                   vert=vert, frag=FMOVE, comps=[], vals=[val, .25, .25, .25])


def w32(n, expr, r, q, blind=False):
    vert = VH + 'layout(location = 1) in uvec4 q;\nlayout(location = 0) out vec4 v;\nvoid main() {\n  uint r = %s;\n' % expr + \
        '  v = vec4(float(r) * (1.0 / 4294967296.0), 0.25, 0.25, 0.25);\n  gl_Position = pos;\n}\n'
    run(n, vert, f32(r & M) / 4294967296.0, q, A32, blind)


w32('w_and', 'q.x & q.y', X & Y, 'and two 32-bit registers')
w32('w_or', 'q.x | q.y', X | Y, 'or two 32-bit registers')
w32('w_xor', 'q.x ^ q.y', X ^ Y, 'xor two 32-bit registers')
w32('w_shl', 'q.x << (q.z & 3u)', X << (Z & 3), 'shl by a register (1)')
w32('w_shr', 'q.x >> (q.z & 3u)', X >> (Z & 3), 'shr by a register (1)')
w32('w_add', 'q.x + q.y', X + Y, 'add two 32-bit registers (no wrap)')
w32('w_cvt', 'q.x', X, 'uint -> float alone')
w32('xw_and', 'q.x & q.w', X & W, 'and x w', blind=True)
w32('xw_xor', 'q.z ^ q.w', Z ^ W, 'xor z w', blind=True)
w32('xw_shr', 'q.y >> (q.w & 3u)', Y >> (W & 3), 'shr by a register (1), y', blind=True)
w32('xw_or', 'q.z | q.x', Z | X, 'or z x', blind=True)
PU = 'layout(push_constant) uniform P { mat4 m; vec4 a; vec4 b; } u;\nlayout(location = 0) out vec4 v;\n'
for n, c, blind in (('w_f2u', 0, False), ('xw_f2u', 1, True)):
    k = int(F(37 + 2 * c, 128) * 1000)
    run(n, VH + PU + 'void main() {\n  uint r = uint(u.a.%s * 1000.0);\n  v = vec4(float(r) / 512.0, 0.25, 0.25, 0.25);\n  gl_Position = pos;\n}\n' % 'xy'[c],
        k / 512, 'float -> uint (%d)' % k, 'vb=1 vcomp=4 vpush=1', blind)
EXT = '#extension GL_EXT_shader_16bit_storage : require\n#extension GL_EXT_shader_explicit_arithmetic_types : require\n'
UB = ('layout(set = 0, binding = 3) uniform U { layout(offset = 64) %s s0; layout(offset = 68) %s s1; } u;\n'
      'layout(location = 0) out vec4 v;\n')
L16 = 'vb=1 vcomp=4 vm=1 ubo=1 f16=1'


def l16(n, typ, expr, val, q, blind=False):
    vert = '#version 450\n' + EXT + 'layout(location = 0) in vec4 pos;\n' + UB % (typ, typ) + \
        'void main() {\n  v = vec4(%s, 0.25, 0.25, 0.25);\n  gl_Position = pos;\n}\n' % expr
    run(n, vert, val, q, L16, blind)


l16('w_ld16u', 'u16vec2', 'float(uint(u.s0.y)) / 65536.0', 0x3f00 / 65536, '16-bit uint load from a UBO (high half of so.x)')
l16('w_ld16h', 'f16vec2', 'float(u.s0.y) * 0.25', 1.75 * 0.25, 'f16 load from a UBO (high half of so.x = 1.75)')
l16('w_ld16l', 'u16vec2', 'float(uint(u.s1.y)) / 65536.0', 0x3e80 / 65536, '16-bit uint load at offset 70')
l16('xw_ld16h', 'f16vec2', 'float(u.s1.y) * 0.25', 1.625 * 0.25, 'f16 load, high half of so.y (0x3e80 = 1.625)', blind=True)

g8.PRED = """iw20 predictions (written before any run)
W1 and/or/xor of two 32-bit registers are single 0x78 groups whose source fields name R4..R7; shl/shr by a register
   are 0x78 groups too (as the immediate forms, the amount in a source field).
W2 uint -> float is one 0x4a group (as ci40); float -> uint is one 0x4a group with another format code.
W3 16-bit loads from a UBO: the shared DMA brings the 32-bit word; the USC unpacks the half with the cap8 H1 high-half bit
   (f16) or an 0x4a unpack (uint16).
"""

if __name__ == '__main__':
    sys.argv[0] = 'geninti'
    sys.exit(g8.main())
