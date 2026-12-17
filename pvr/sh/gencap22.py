#!/usr/bin/env python3
"""Batch cap22: vertex fetch (PDS side) and integer attributes. captri = pvr/captri5.c (a2f=VkFormat a2sz=bytes; data =
the first a2sz bytes of A2PAT = 38 48 58 68 10 20 30 40 05 06 07 08 11 22 33 44). Fit in CAPDIR, blind in CAPDIR/blind.
usage: gencap22.py CAPDIR [--push-from DIR] [--list]
Families: N = components of a vec4 f32 attribute used (a2=1, Q2), T = attribute formats, I = integer attributes and
what the vertex program does with them (convert, mask, shift, byte extract, index into the push matrix).
Every run: fragment o = v, varying v computed in the vertex program, picture checked (unorm8, tol 1).
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import RUNS, FMOVE, VH, UD, unorm8, word, Fraction
RUNS.clear(); g8.MAXRUNS = 60; g8.BLINDMIN = 12
PAT = [0x38, 0x48, 0x58, 0x68, 0x10, 0x20, 0x30, 0x40, 0x05, 0x06, 0x07, 0x08, 0x11, 0x22, 0x33, 0x44]
Q2 = [Fraction(56, 128), Fraction(72, 128), Fraction(88, 128), Fraction(104, 128)]
UV = [Fraction(3 + 2 * k, 128) for k in range(24)]          # vpush data: m (column-major), a, b
VKF = dict(r8g8_unorm=16, rgba8_unorm=37, rgba8_snorm=38, rgba8_uscaled=39, rgba8_uint=41, rgba8_sint=42, bgra8_unorm=44,
           rg16_unorm=77, rg16_uint=81, rgba16_unorm=91, rgba16_snorm=92, rgba16_uint=95, rgba16_sint=96,
           r32_uint=98, r32_sint=99, rg32_uint=101, rgba32_uint=107)
SIZE = dict(r8g8_unorm=2, rgba8_unorm=4, rgba8_snorm=4, rgba8_uscaled=4, rgba8_uint=4, rgba8_sint=4, bgra8_unorm=4,
            rg16_unorm=4, rg16_uint=4, rgba16_unorm=8, rgba16_snorm=8, rgba16_uint=8, rgba16_sint=8,
            r32_uint=4, r32_sint=4, rg32_uint=8, rgba32_uint=16)
H = Fraction(1, 4)


def u(n, k): return int.from_bytes(bytes(PAT[n * k:n * k + n]), 'little')


def run(name, fam, decl, body, vals, q, blind=False, args='vb=1 vcomp=4 a2=1'):
    vals = [Fraction(x) for x in vals]
    for x in vals: assert Fraction(1, 64) <= x <= Fraction(63, 64), (name, float(x))
    vert = VH + decl + 'layout(location = 0) out vec4 v;\nvoid main() {\n  ' + body + '\n  gl_Position = pos;\n}\n'
    RUNS[name] = dict(fam=fam, blind=blind, args=args, q=q, exp=word([unorm8(x) for x in vals]), tol=1, vert=vert,
                      frag=FMOVE, comps=[], vals=[float(x) for x in vals])


def fmt(f): return 'vb=1 vcomp=4 a2f=%d a2sz=%d' % (VKF[f], SIZE[f])


# ---- N: components of q used (vec4 f32, Q2 = 0.4375 0.5625 0.6875 0.8125) --------------------------------------------
QD = 'layout(location = 1) in vec4 q;\n'
for k in ('x', 'y', 'z', 'w', 'xy', 'xz', 'xw', 'yz', 'zw', 'xyz', 'xzw', 'yzw'):
    comps = (list(k) + ['H'] * 4)[:4]
    run('n_' + k, 'N', QD, 'v = vec4(%s);' % ', '.join('q.' + x if x != 'H' else '0.25' for x in comps),
        [Q2['xyzw'.index(x)] if x != 'H' else H for x in comps], 'q components used: ' + k)
run('n_zx', 'N', QD, 'v = vec4(q.z, q.x, 0.25, 0.25);', [Q2[2], Q2[0], H, H], 'q.z used before q.x')
run('n_wy', 'N', QD, 'v = vec4(q.w, q.y, 0.25, 0.25);', [Q2[3], Q2[1], H, H], 'q.w used before q.y')
run('n_pz', 'N', QD, 'v = vec4(q.y, pos.z, 0.25, 0.25);', [Q2[1], Fraction(1, 2), H, H], 'q.y and pos.z')
run('xn_yw', 'N', QD, 'v = vec4(q.y, q.w, q.w, 0.25);', [Q2[1], Q2[3], Q2[3], H], 'q.y, q.w', blind=True)
run('xn_xyw', 'N', QD, 'v = vec4(q.x, q.y, q.w, 0.25);', [Q2[0], Q2[1], Q2[3], H], 'q.x, q.y, q.w', blind=True)
run('xn_wz', 'N', QD, 'v = vec4(q.w, q.z, 0.25, 0.25);', [Q2[3], Q2[2], H, H], 'q.w before q.z', blind=True)
# ---- T: formats seen as float ---------------------------------------------------------------------------------------
n8 = [Fraction(b, 255) for b in PAT[:4]]
n16 = [Fraction(u(2, k), 65535) for k in range(4)]
run('t_u8', 'T', QD, 'v = q;', n8, 'rgba8 unorm', args=fmt('rgba8_unorm'))
run('t_u8xz', 'T', QD, 'v = vec4(q.x, q.z, 0.25, 0.25);', [n8[0], n8[2], H, H], 'rgba8 unorm, x and z only', args=fmt('rgba8_unorm'))
run('t_bgra8', 'T', QD, 'v = q;', [n8[2], n8[1], n8[0], n8[3]], 'bgra8 unorm', args=fmt('bgra8_unorm'))
run('t_s8', 'T', QD, 'v = q;', [Fraction(b, 127) for b in PAT[:4]], 'rgba8 snorm (positive bytes)', args=fmt('rgba8_snorm'))
run('t_rg8', 'T', QD, 'v = vec4(q.xy, 0.25, 0.25);', n8[:2] + [H, H], 'rg8 unorm (2 bytes, record padded)', args=fmt('r8g8_unorm'))
run('t_u16', 'T', QD, 'v = q;', n16, 'rgba16 unorm', args=fmt('rgba16_unorm'))
run('t_rg16', 'T', QD, 'v = vec4(q.xy, 0.25, 0.25);', n16[:2] + [H, H], 'rg16 unorm', args=fmt('rg16_unorm'))
run('t_us8', 'T', QD, 'v = q / 128.0;', [Fraction(b, 128) for b in PAT[:4]], 'rgba8 uscaled', args=fmt('rgba8_uscaled'))
run('t_h4xy', 'T', QD, 'v = vec4(q.xy, 0.25, 0.25);', Q2[:2] + [H, H], 'half4 (a2=2), x and y only', args='vb=1 vcomp=4 a2=2')
run('xt_s16', 'T', QD, 'v = q;', [Fraction(u(2, k), 32767) for k in range(4)], 'rgba16 snorm (positive)', blind=True, args=fmt('rgba16_snorm'))
run('xt_u8yw', 'T', QD, 'v = vec4(q.y, q.w, 0.25, 0.25);', [n8[1], n8[3], H, H], 'rgba8 unorm, y and w', blind=True, args=fmt('rgba8_unorm'))
run('xt_h4zw', 'T', QD, 'v = vec4(q.zw, 0.25, 0.25);', Q2[2:] + [H, H], 'half4, z and w only', blind=True, args='vb=1 vcomp=4 a2=2')
# ---- I: integer attributes and integer operations -------------------------------------------------------------------
UD4 = 'layout(location = 1) in uvec4 q;\n'
ID4 = 'layout(location = 1) in ivec4 q;\n'
UD2 = 'layout(location = 1) in uvec2 q;\n'
UD1 = 'layout(location = 1) in uint q;\n'
w16 = [u(2, k) for k in range(4)]
w32 = [u(4, k) for k in range(4)]
F = Fraction
run('i_u8', 'I', UD4, 'v = vec4(q) / 128.0;', [F(b, 128) for b in PAT[:4]], 'rgba8 uint, convert', args=fmt('rgba8_uint'))
run('i_s8', 'I', ID4, 'v = vec4(q) / 128.0;', [F(b, 128) for b in PAT[:4]], 'rgba8 sint, convert', args=fmt('rgba8_sint'))
run('i_u8m', 'I', UD4, 'v = vec4(q & 31u) / 32.0 + 0.125;', [F(b & 31, 32) + F(1, 8) for b in PAT[:4]], 'rgba8 uint, mask', args=fmt('rgba8_uint'))
run('i_u16', 'I', UD4, 'v = vec4(q >> 9u) / 64.0;', [F(x >> 9, 64) for x in w16], 'rgba16 uint, shift', args=fmt('rgba16_uint'))
run('i_u16m', 'I', UD4, 'v = vec4(q & 63u) / 64.0 + 0.0625;', [F(x & 63, 64) + F(1, 16) for x in w16], 'rgba16 uint, mask', args=fmt('rgba16_uint'))
run('i_s16', 'I', ID4, 'v = vec4(q >> 9) / 64.0;', [F(x >> 9, 64) for x in w16], 'rgba16 sint, arithmetic shift', args=fmt('rgba16_sint'))
run('i_rg16', 'I', UD2, 'v = vec4(vec2(q >> 9u) / 64.0, 0.25, 0.25);', [F(x >> 9, 64) for x in w16[:2]] + [H, H], 'rg16 uint', args=fmt('rg16_uint'))
run('i_u32b', 'I', UD1, 'v = vec4(uvec4(q, q >> 8u, q >> 16u, q >> 24u) & 255u) / 256.0;', [F(b, 256) for b in PAT[:4]],
    'r32 uint, byte extract by shift and mask', args=fmt('r32_uint'))
run('i_u32bf', 'I', UD1, 'v = vec4(bitfieldExtract(q, 0, 8), bitfieldExtract(q, 8, 8), bitfieldExtract(q, 16, 8), bitfieldExtract(q, 24, 8)) / 256.0;',
    [F(b, 256) for b in PAT[:4]], 'r32 uint, bitfieldExtract', args=fmt('r32_uint'))
run('i_s32', 'I', 'layout(location = 1) in int q;\n', 'v = vec4(ivec4(q, q >> 8, q >> 16, q >> 24) & 255) / 256.0;', [F(b, 256) for b in PAT[:4]],
    'r32 sint, shift and mask', args=fmt('r32_sint'))
run('i_rg32', 'I', UD2, 'v = vec4(q.x & 255u, q.y & 255u, q.x >> 24u, q.y >> 24u) / 256.0;',
    [F(PAT[0], 256), F(PAT[4], 256), F(PAT[3], 256), F(PAT[7], 256)], 'rg32 uint, mask and shift', args=fmt('rg32_uint'))
run('i_u32x4', 'I', UD4, 'v = vec4(q & 255u) / 256.0;', [F(x % 256, 256) for x in w32], 'rgba32 uint, mask', args=fmt('rgba32_uint'))
M = lambda c, r: UV[4 * c + r]
run('i_idx', 'I', UD4 + UD, 'v = u.m[q.x & 3u] * 4.0;', [4 * M(PAT[0] & 3, r) for r in range(4)], 'index the push matrix by attribute bits',
    args=fmt('rgba8_uint') + ' vpush=1')
run('i_idx2', 'I', UD4 + UD, 'v = vec4(u.m[q.y & 3u][q.z & 3u], u.m[q.w & 3u][0], 0.25, 0.25) * 2.0;',
    [2 * M(PAT[1] & 3, PAT[2] & 3), 2 * M(PAT[3] & 3, 0), F(1, 2), F(1, 2)], 'two dynamic indices', args=fmt('rgba8_uint') + ' vpush=1')
run('i_add', 'I', UD4, 'v = vec4(q + uvec4(8u)) / 128.0;', [F(b + 8, 128) for b in PAT[:4]], 'integer add then convert', args=fmt('rgba8_uint'))
run('i_mul', 'I', UD4, 'v = vec4(q * 3u) / 512.0;', [F(b * 3, 512) for b in PAT[:4]], 'integer multiply then convert', args=fmt('rgba8_uint'))
run('xi_u8s', 'I', UD4, 'v = vec4(q >> 2u) / 32.0;', [F(b >> 2, 32) for b in PAT[:4]], 'rgba8 uint, shift', blind=True, args=fmt('rgba8_uint'))
run('xi_u16b', 'I', UD4, 'v = vec4(q >> 8u) / 128.0;', [F(x >> 8, 128) for x in w16], 'rgba16 uint, high byte', blind=True, args=fmt('rgba16_uint'))
run('xi_u32b2', 'I', UD1, 'v = vec4(uvec4(q >> 24u, q >> 16u, q >> 8u, q) & 255u) / 256.0;', [F(b, 256) for b in PAT[3::-1]],
    'r32 uint, bytes reversed', blind=True, args=fmt('r32_uint'))
run('xi_s8m', 'I', ID4, 'v = vec4(q & 15) / 16.0 + 0.25;', [F(b & 15, 16) + H for b in PAT[:4]], 'rgba8 sint, mask', blind=True, args=fmt('rgba8_sint'))
run('xi_idx', 'I', UD4 + UD, 'v = u.m[q.w & 3u] * 4.0;', [4 * M(PAT[3] & 3, r) for r in range(4)], 'index by q.w', blind=True,
    args=fmt('rgba8_uint') + ' vpush=1')
run('xi_u16a', 'I', UD4, 'v = vec4((q >> 10u) + uvec4(4u)) / 64.0;', [F((x >> 10) + 4, 64) for x in w16], 'rgba16 uint, shift and add',
    blind=True, args=fmt('rgba16_uint'))

g8.PRED = """cap22 predictions (written before any run)
V1 fetch: one DMA per run of consecutive used components (ctrl = last<<31 | ao<<13 | words), base + byte offset of the
   first word; components of q get registers R(4 + first used + rank among used) (fit on cap18 c_rq*/xc_r*, c_k0).
   Unused leading/trailing components are not fetched; pos (R0..R3) is fetched as before.
V2 the order of use in the shader does not change the fetch (n_zx = n_xz, n_wy = n_yw in PDS data and registers).
T1 8- and 16-bit formats are fetched as raw words (rgba8: 1 word, rgba16: 2 words, rg16/rg8: 1 word) and converted in
   USC (unpack groups before the first use); bgra8 = rgba8 with components swapped in USC; snorm/uscaled change only
   the unpack group.
I1 integer attributes: 32-bit ones need no conversion group; 8/16-bit ones are unpacked in USC; shifts and masks are new
   integer groups; a dynamic push-matrix index is an indexed shared-register read (new form).
"""

if __name__ == '__main__':
    sys.argv[0] = 'gencap22'
    sys.exit(g8.main())
