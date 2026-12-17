#!/usr/bin/env python3
"""Fragment shader variants of tri.frag, to learn the output/colour groups of the vendor fragment program.

usage: genfrag.py OUTDIR [--spv]    writes OUTDIR/<name>/tri.frag (+ tri.frag.spv, tri.vert.spv with --spv, host glslc)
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


def main():
    out = sys.argv[1]; spv = '--spv' in sys.argv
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
