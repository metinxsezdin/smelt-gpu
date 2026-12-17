#!/usr/bin/env python3
"""Fragment shader variants of tri.frag, to learn the output/colour groups of the vendor fragment program.

usage: genfrag.py OUTDIR [--spv] [--batch2]
                                    --batch2: the second batch (B2 below, 39 variants, see ISA-FRAG-NOTES.md); writes OUTDIR/<name>/tri.frag (+ tri.frag.spv, tri.vert.spv with --spv, host glslc)
                                    and prints the captri command and the expected pixel word of each variant

Each variant is ONE captri run in "va" mode (vadump_gfx), dir=OUTDIR/<name>, colour = the printed word, so captri
itself checks the picture. Only tri.frag changes; push constant range (offset 32, 16 bytes), location 0, vec4 output,
the vertex shader and every captri option stay as in the baseline. Host glslc only makes SPIR-V; the vendor compiler
runs on the phone inside captri. Compare per variant: the USC program at the fragment slot (0xe000249680 in the
baseline; the address can move), and the PDS data block that DMAs the colour (0x90002004 in the baseline): a swizzle
may be done by the DMA instead of the code.
Push constant colour (all variants): R 0x21, G 0x5a, B 0x96, A 0xc3 (ABGR 0xc3965a21), captri colour=... must be set
to the same word for the constants (see the note printed at the end).
"""
import os, shutil, subprocess, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tools'))

C = (0x21, 0x5a, 0x96, 0xc3)
HEAD = '#version 450\nlayout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\nlayout(location = 0) out vec4 o;\n'
# name: (expression, expected bytes R G B A as a function of the input bytes, what it shows)
V = {
    'f00_base':  ('p.c', lambda r, g, b, a: (r, g, b, a), 'repeat of the baseline with the new colour: rounding of non-0/255 values'),
    'f01_yxzw':  ('p.c.yxzw', lambda r, g, b, a: (g, r, b, a), 'source field of G0/G1 (or a DMA change)'),
    'f02_zyxw':  ('p.c.zyxw', lambda r, g, b, a: (b, g, r, a), 'source field of G0/G2'),
    'f03_wyzx':  ('p.c.wyzx', lambda r, g, b, a: (a, g, b, r), 'source field of G0/G3, bit 25'),
    'f04_xxxx':  ('p.c.xxxx', lambda r, g, b, a: (r, r, r, r), 'one source in all four groups'),
    'f05_wwww':  ('p.c.wwww', lambda r, g, b, a: (a, a, a, a), 'S=4 in all groups'),
    'f06_xyz1':  ('vec4(p.c.xyz, 1.0)', lambda r, g, b, a: (r, g, b, 255), 'an immediate 1.0 in the A group'),
    'f07_k':     ('vec4(0.25, 0.5, 0.75, 1.0)', lambda r, g, b, a: (64, 128, 191, 255), 'immediates only, no push constant use (64 = round(63.75), 191 = round(191.25))'),
    'f08_x001':  ('vec4(p.c.x, 0.0, 0.0, 1.0)', lambda r, g, b, a: (r, 0, 0, 255), 'immediate 0 and 1 next to one source'),
    'f09_half':  ('p.c * 0.5', None, 'one float multiply per channel (expected word: see note)'),
    'f10_sq':    ('p.c * p.c', None, 'register x register float multiply'),
    'f11_add':   ('p.c + vec4(0.125)', None, 'float add with an immediate'),
}


def word(t): return t[0] | t[1] << 8 | t[2] << 16 | t[3] << 24


def unorm(x): return max(0, min(255, int(x * 255.0 + 0.5)))


def expected(name, expr, f):
    if f: return word(f(*C))
    c = [k / 255.0 for k in C]
    if name == 'f09_half': return word([unorm(x * 0.5) for x in c])
    if name == 'f10_sq': return word([unorm(x * x) for x in c])
    if name == 'f11_add': return word([unorm(min(1.0, x + 0.125)) for x in c])


# ---- batch 2 (proposed 2026-12-17, not run): float ALU forms, min/max/saturate, varyings, gl_FragCoord, texture last ----
# name: (fragment body, push colour word, expected(c) -> 4 floats in 0..1 or None, vertex variant, what)
# vertex variant: None = sh/tri.vert; 'vary' = tri.vert + two constant smooth outputs; 'flat' = same, flat.
# Texture variants ('tex') need captri changes (descriptor set with a 1x1 RGBA8 image 0xc3965a21 + sampler); listed only.
K = 0xc3965a21
VC = (33 / 255, 90 / 255, 150 / 255, 195 / 255)   # the varying the vertex variants write (same as the colour)
B2 = {
    # float multiply / add with register, constant and negated operands (B field, constant source)
    'b00_mul_rr1': ('o = p.c * p.c.yzwx;', K, lambda c: [c[i] * c[(i + 1) % 4] for i in range(4)], None, 'fmul, second source != first (B field held out)'),
    'b01_mul_rr2': ('o = p.c * p.c.wzyx;', K, lambda c: [c[i] * c[3 - i] for i in range(4)], None, 'fmul, B field all values'),
    'b02_add_rr':  ('o = p.c + p.c.yzwx;', K, lambda c: [c[i] + c[(i + 1) % 4] for i in range(4)], None, 'fadd reg+reg (compare memisa op_fadd)'),
    'b03_sub_rr':  ('o = p.c.yzwx - p.c;', K, lambda c: [c[(i + 1) % 4] - c[i] for i in range(4)], None, 'negated register operand'),
    'b04_rsub_k':  ('o = 1.0 - p.c;', K, lambda c: [1 - x for x in c], None, 'negated register + constant 1.0'),
    'b05_neg':     ('o = -p.c + 0.75;', K, lambda c: [0.75 - x for x in c], None, 'negation with another constant'),
    'b06_mul_q':   ('o = p.c * 0.25;', K, lambda c: [x * 0.25 for x in c], None, 'constant 0.25 (constant index vs 0.5)'),
    'b07_mul_2':   ('o = p.c * 2.0;', K, lambda c: [x * 2 for x in c], None, 'constant 2.0, result clamped by unorm'),
    'b08_mul_34':  ('o = p.c * 0.75;', K, lambda c: [x * 0.75 for x in c], None, 'non power of two constant'),
    'b09_mul_odd': ('o = p.c * 0.3;', K, lambda c: [x * 0.3 for x in c], None, 'arbitrary constant: code, PDS copy or table?'),
    'b10_add_h':   ('o = p.c + 0.5;', K, lambda c: [x + 0.5 for x in c], None, 'fadd constant 0.5 (same index as fmul 0.5?)'),
    'b11_add_odd': ('o = p.c + 0.3;', K, lambda c: [x + 0.3 for x in c], None, 'fadd arbitrary constant'),
    'b12_mix_k':   ('o = vec4(p.c.x * 0.5, p.c.y + 0.125, p.c.z * p.c.z, p.c.w);', K, lambda c: [c[0] * .5, c[1] + .125, c[2] * c[2], c[3]], None, 'one program, four forms (opcode bits 7/13 per group)'),
    'b13_mad_rr':  ('o = p.c * p.c.yzwx + p.c.zwxy;', K, lambda c: [c[i] * c[(i + 1) % 4] + c[(i + 2) % 4] for i in range(4)], None, 'fma, three register sources'),
    'b14_mad_k':   ('o = p.c * 0.5 + 0.25;', K, lambda c: [x * .5 + .25 for x in c], None, 'fma with two constants'),
    'b15_mad_rk':  ('o = p.c * p.c + 0.125;', K, lambda c: [x * x + .125 for x in c], None, 'fma register, register, constant'),
    'b16_min_rr':  ('o = min(p.c, p.c.yzwx);', K, lambda c: [min(c[i], c[(i + 1) % 4]) for i in range(4)], None, 'fmin (memisa: bit 40 vs fmax)'),
    'b17_max_rr':  ('o = max(p.c, p.c.yzwx);', K, lambda c: [max(c[i], c[(i + 1) % 4]) for i in range(4)], None, 'fmax'),
    'b18_min_k':   ('o = min(p.c, vec4(0.5));', K, lambda c: [min(x, .5) for x in c], None, 'fmin constant'),
    'b19_max_k':   ('o = max(p.c, vec4(0.5));', K, lambda c: [max(x, .5) for x in c], None, 'fmax constant'),
    'b20_sat':     ('o = clamp(p.c * 2.0 - 0.5, 0.0, 1.0);', K, lambda c: [x * 2 - .5 for x in c], None, 'saturate: modifier or min/max groups?'),
    'b21_abs':     ('o = abs(p.c - 0.5);', K, lambda c: [abs(x - .5) for x in c], None, 'abs modifier'),
    'b22_dot':     ('o = vec4(dot(p.c.xyz, p.c.xyz));', K, lambda c: [sum(x * x for x in c[:3])] * 4, None, 'reduction, one result splatted'),
    'b23_half_rnd': ('o = p.c * 0.5;', 0x0d0bff07, lambda c: [x * .5 for x in c], None, 'rounding: f32 half-down 06057f03, half-even 06068004, f16 07068003'),
    # varyings (only the shaders change; captri already loads tri.vert.spv from the variant dir)
    'b24_vary':    ('o = v0;', K, lambda c: list(VC), 'vary', 'smooth varying, constant over the triangle'),
    'b25_flat':    ('o = v0;', K, lambda c: list(VC), 'flat', 'flat varying'),
    'b26_vary_sw': ('o = v0.wzyx;', K, lambda c: list(VC[::-1]), 'vary', 'varying swizzle'),
    'b27_vary_mul': ('o = v0 * p.c;', K, lambda c: [VC[i] * c[i] for i in range(4)], 'vary', 'varying x push constant'),
    'b28_vary_add': ('o = v0 + v1;', K, lambda c: [x + .125 for x in VC], 'vary', 'two varyings (v1 = 0.125)'),
    'b29_vary_k':  ('o = v0 * 0.5;', K, lambda c: [x * .5 for x in VC], 'vary', 'varying x constant'),
    # gl_FragCoord (pixel centres: fract(x) = fract(y) = 0.5; z = 0.5 from tri.vert; w = 1)
    'b30_fc_frac': ('o = vec4(fract(gl_FragCoord.xy), 0.0, 1.0);', K, lambda c: [.5, .5, 0, 1], None, 'gl_FragCoord.xy (127 or 128: rounding again)'),
    'b31_fc_z':    ('o = vec4(gl_FragCoord.z * 0.5, gl_FragCoord.w, 0.0, 1.0);', K, lambda c: [.25, 1, 0, 1], None, 'gl_FragCoord.zw'),
    'b32_fc_mul':  ('o = p.c * gl_FragCoord.w;', K, lambda c: list(c), None, 'gl_FragCoord.w x register'),
    'b33_fc_rnd':  ('o = vec4(fract(gl_FragCoord.xy) * 0.5, 0.0, 1.0);', K, lambda c: [.25, .25, 0, 1], None, 'gl_FragCoord.xy with arithmetic (no halves)'),
    # texture sampling: LAST, needs captri changes (see ISA-FRAG-NOTES.md); texture = 1x1 RGBA8 c3965a21, nearest
    'b34_tex_k':   ('o = texture(s, vec2(0.5));', K, lambda c: list(c), 'tex', 'sample, constant coordinate'),
    'b35_fetch':   ('o = texelFetch(s, ivec2(0), 0);', K, lambda c: list(c), 'tex', 'texel fetch'),
    'b36_tex_v':   ('o = texture(s, v0.xy);', K, lambda c: list(c), 'tex+vary', 'sample at a varying coordinate'),
    'b37_tex_mul': ('o = texture(s, vec2(0.5)) * 0.5;', K, lambda c: [x * .5 for x in c], 'tex', 'sample result into the fmul form'),
    'b38_tex_sw':  ('o = texture(s, vec2(0.5)).wzyx;', K, lambda c: list(c[::-1]), 'tex', 'sample result swizzled'),
}

VERT = {
    'vary': 'layout(location = 0) out vec4 v0;\nlayout(location = 1) out vec4 v1;\n',
    'flat': 'layout(location = 0) flat out vec4 v0;\nlayout(location = 1) flat out vec4 v1;\n',
}


def f32(x):
    import struct
    return struct.unpack('<f', struct.pack('<f', x))[0]


def unorm_hd(x):
    """unorm8 as measured in batch 1: x*255 rounded to f32, halves rounded DOWN (ISA-FRAG-NOTES.md, fits f00/f09/f10/f11)."""
    import math
    y = f32(min(1.0, max(0.0, x)) * 255.0)
    return max(0, min(255, math.ceil(y - 0.5)))


def batch2(out, spv):
    here = os.path.dirname(os.path.abspath(__file__))
    if spv:
        import paths
        glslc = paths.glslc()
    vsrc = open(os.path.join(here, 'tri.vert')).read()
    for name, (body, col, f, vv, what) in B2.items():
        d = os.path.join(out, name); os.makedirs(d, exist_ok=True)
        kind = vv or ''
        head = HEAD
        if 'vary' in kind or kind == 'flat':
            q = 'flat ' if kind == 'flat' else ''
            head += 'layout(location = 0) %sin vec4 v0;\nlayout(location = 1) %sin vec4 v1;\n' % (q, q)
        if 'tex' in kind:
            head += 'layout(set = 0, binding = 0) uniform sampler2D s;\n'
        open(os.path.join(d, 'tri.frag'), 'w').write(head + 'void main() { %s } // %s\n' % (body, what))
        vfile = os.path.join(here, 'tri.vert')
        if 'vary' in kind or kind == 'flat':
            v = vsrc.replace('void main() {', VERT['flat' if kind == 'flat' else 'vary'] + 'void main() {', 1)
            v = v.replace('gl_Position =', 'v0 = vec4(%r, %r, %r, %r); v1 = vec4(0.125);\n  gl_Position =' % VC, 1)
            vfile = os.path.join(d, 'tri.vert'); open(vfile, 'w').write(v)
        if spv:
            subprocess.check_call([glslc, '-fshader-stage=frag', os.path.join(d, 'tri.frag'), '-o', os.path.join(d, 'tri.frag.spv')])
            subprocess.check_call([glslc, '-fshader-stage=vert', vfile, '-o', os.path.join(d, 'tri.vert.spv')])
        c = [f32(((col >> 8 * i) & 255) / 255.0) for i in range(4)]
        e = word([unorm_hd(x) for x in f(c)])
        print('%-13s push=%08x expect=%08x %-5s %-44s %s' % (name, col, e, kind or '-', body, what))
    print('note: expect = unorm8 with halves rounded down (batch 1 model). tex variants need captri changes first (not made).')


def main():
    out = sys.argv[1]; spv = '--spv' in sys.argv
    if '--batch2' in sys.argv: return batch2(out, spv)
    here = os.path.dirname(os.path.abspath(__file__))
    if spv:
        import paths
        glslc = paths.glslc()
    for name, (expr, f, what) in V.items():
        d = os.path.join(out, name); os.makedirs(d, exist_ok=True)
        open(os.path.join(d, 'tri.frag'), 'w').write(HEAD + 'void main() { o = %s; } // %s\n' % (expr, what))
        if spv:
            subprocess.check_call([glslc, '-fshader-stage=frag', os.path.join(d, 'tri.frag'), '-o', os.path.join(d, 'tri.frag.spv')])
            subprocess.check_call([glslc, os.path.join(here, 'tri.vert'), '-o', os.path.join(d, 'tri.vert.spv')])
        print('%-10s colour=%08x  %-28s %s' % (name, expected(name, expr, f), expr, what))
    print('note: captri colour= sets both the push constant and the checked word. For these runs the push constant must be\n'
          '0xc3965a21 and the check the printed word: captri needs a separate expect= option (not added; or accept its FAIL\n'
          'line and read the pixel word from its output). f09-f11 words assume round-to-nearest unorm conversion (f00 checks it).')


main()
