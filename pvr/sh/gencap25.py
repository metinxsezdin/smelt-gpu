#!/usr/bin/env python3
"""Capture batch 25 (cap25lin): LINEAR sampled textures in formats the Smelt driver lacks (R16F, RG16F, A8, RG8, RG32F).
One captri9 run each, vendor Vulkan driver only, at most 16 runs. Goal: the texture image entry (TEXTURE-NOTES 12-13,
+0 bits 16-23 format code, swizzle selects, +8/+0xc pitch field) for each new format, read by tools/texstate.py.

usage: gencap25.py OUTDIR [--spv] [--list]
    OUTDIR/push/tex/<name>/  tri.vert, tri.frag (+ .spv with --spv)       OUTDIR/jobs.txt  input of sh/runcap.py
    OUTDIR/plan.txt          question and expected picture per run
Every run: target 32x32, one oversized triangle (pos=2), o = texture(s, gl_FragCoord.xy / 32), nearest, repeat;
check=tex: captri9 compares every pixel with its own texel_read model (the whole texture, every row: catches a wrong
row pitch). Texels: pattern=grad, texel (x, y) bytes R = 16+32x, G = 16+32y (B, A unused by these formats).
Float formats store byte/255 (half or float); the RGBA8 target reads the byte back (checked below for every byte used).
Nothing here was run when written.
"""
import os, shutil, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from gentex import TRI_VERT, unorm_hd, vary_vert

GLSLC = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/shader-tools/darwin-x86_64/glslc')
FRAG = ('#version 450\nlayout(set = 0, binding = 0) uniform sampler2D s;\nlayout(location = 0) out vec4 o;\n'
        'void main() { o = texture(s, gl_FragCoord.xy / 32.0); }\n')
BASE = 'tex=1 pattern=grad textiling=linear pos=2 check=tex'
# texfmt -> (bytes per texel, read model: texel bytes (r, g) -> R,G,B,A read by the shader, float?)
UVVERT = vary_vert('vec4((c.x + 1.0) * 0.5, (y + 1.0) * 0.5, 0.0, 0.0)')   # pos=2: uv = gl_FragCoord / 32 exactly
UVFRAG = ('#version 450\nlayout(set = 0, binding = 0) uniform sampler2D s;\nlayout(location = 0) in vec4 v0;\n'
          'layout(location = 0) out vec4 o;\nvoid main() { o = texture(s, v0.xy); }\n')
FMT = {'rgba8': (4, lambda r, g: None, 0), 'r16f': (2, lambda r, g: (r, 0, 0, 255), 1), 'rg16f': (4, lambda r, g: (r, g, 0, 255), 1),
       'a8khr': (1, lambda r, g: (0, 0, 0, r), 0), 'a8': (1, lambda r, g: (0, 0, 0, r), 0),
       'rg8': (2, lambda r, g: (r, g, 0, 255), 0), 'rg32f': (8, lambda r, g: (r, g, 0, 255), 1)}
R = []


def run(name, fmt, w, h, q, extra='', swz=None, mode='va', base=BASE, vert=TRI_VERT, frag=FRAG):
    assert len(R) <= 16
    args = '%s texfmt=%s texw=%d texh=%d' % (base, fmt, w, h) + (' tol=1' if FMT[fmt][2] else '') + \
        (' swz=' + swz if swz else '') + (' ' + extra if extra else '')
    R.append(dict(name=name, fmt=fmt, w=w, h=h, swz=swz, args=args, q=q, mode=mode, vert=vert, frag=frag))


def read(fmt, x, y, swz=None):
    r, g = (16 + 32 * x) & 255, (16 + 32 * y) & 255
    if fmt == 'rgba8': return (r, g, (8 * x + 3 * y + 64) & 255, 255)
    t = FMT[fmt][1](r, g)
    if fmt == 'a8' and not swz: return t                       # captri default view swizzle 000r of R8 = 0,0,0,R
    if swz:
        base = (r, 0, 0, 255) if fmt == 'a8' else (r,) + t[1:]  # a8 with swz: swizzle applies to R8's R,0,0,1
        base = FMT[fmt][1](r, g) if fmt != 'a8' else base
        return tuple(0 if c == '0' else 255 if c == '1' else base['rgba'.index(c)] for c in swz)
    return t


def picture(r):
    """Rows of the expected texture (what each texel reads as, R,G,B,A hex); the 32x32 picture is it scaled by 32/w, 32/h."""
    return [' '.join('%02x%02x%02x%02x' % read(r['fmt'], x, y, r['swz']) for x in range(r['w'])) for y in range(r['h'])]


# R16F next
run('r16f_4x4', 'r16f', 4, 4, 'R16_SFLOAT linear 4x4: format code, swizzle R,0,0,1, pitch field (8 bytes/row?)')
run('r16f_5x3', 'r16f', 5, 3, 'R16_SFLOAT 5x3: row 10 bytes, vendor rowPitch (TEXLAYOUT) and the +0xc row-length field')
run('r16f_5x3h', 'r16f', 5, 3, 'as r16f_5x3, written through a host map (texhost=1): same entry?', extra='texhost=1')
run('r16f_swz', 'r16f', 4, 4, 'R16F view swizzle rrr1: only the select bits change', swz='rrr1')
run('rg16f_4x4', 'rg16f', 4, 4, 'R16G16_SFLOAT linear 4x4')
run('rg16f_5x3', 'rg16f', 5, 3, 'R16G16_SFLOAT 5x3 (row 20 bytes)')
run('rg16f_swz', 'rg16f', 5, 3, 'RG16F view swizzle gr01', swz='gr01')
run('a8_4x4', 'a8khr', 4, 4, 'A8_UNORM_KHR 4x4 (falls back to R8 + 000r when the device lacks VK_KHR_maintenance5: see .out)')
run('a8_5x3', 'a8khr', 5, 3, 'A8 5x3 (row 5 bytes, odd)')
run('a8r8_4x4', 'a8', 4, 4, 'reference: R8_UNORM with view swizzle 000r (what a8 was in batch 6), compare with a8_4x4')
run('rg8_4x4', 'rg8', 4, 4, 'R8G8_UNORM linear 4x4')
run('rg8_5x3', 'rg8', 5, 3, 'R8G8_UNORM 5x3 (row 10 bytes)')
run('rg8_8x2', 'rg8', 8, 2, 'R8G8_UNORM 8x2 (non-square, row 16 bytes)')
run('rg32f_4x4', 'rg32f', 4, 4, 'R32G32_SFLOAT linear 4x4')
run('rg32f_5x3', 'rg32f', 5, 3, 'R32G32_SFLOAT 5x3 (row 40 bytes)')
run('rg32f_8x2', 'rg32f', 8, 2, 'R32G32_SFLOAT 8x2')

# --k03: separate replay-base group (folder k03base, fulllog logger as cap9base k02L). Per-vertex UV varying (pos=2: uv =
# gl_FragCoord/32), plain texture(s, uv) (expected one-word sample b388303e as cap23 b_none), 4x4 RGBA8 linear host-written
# texture (16 distinct texels: B = 8x+3y+64 breaks the symmetry), clamp to edge.
K03 = []
KB = 'tex=1 pattern=grad textiling=linear texhost=1 pos=2 addr=2'
for nm, tgt, extra, q in (
        ('k03L', 'tiling=linear', 'check=tex', 'REPLAY BASE: linear RGBA8 32x32 target, nearest'),
        ('k03L_rgba', '', 'check=tex', 'REPLAY BASE: RGBA8 optimal 32x32 target (= k02L target), nearest'),
        ('k03L_lin', 'tiling=linear', 'filter=linear', 'REPLAY BASE: linear filter, linear target; no expect, picture is data')):
    run(nm, 'rgba8', 4, 4, q, mode='log', base=(KB + ' ' + tgt + ' ' + extra).replace('  ', ' '), vert=UVVERT, frag=UVFRAG)
    K03.append(R.pop())


def half_rt(c):
    """byte c -> half (round to nearest, as captri9's half()) -> unorm8 of the target."""
    h = struct.unpack('<e', struct.pack('<e', c / 255.0))[0]
    return unorm_hd(h)


def selfcheck():
    bad = 0
    for c in range(16, 256, 1):
        if half_rt(c) != c: bad += 1; print('half round trip fails for byte', c)
        if unorm_hd(struct.unpack('<f', struct.pack('<f', c / 255.0))[0]) != c: bad += 1; print('f32 round trip fails', c)
    for r in R:
        # every texel's pixels: x in [0,32) maps to texel floor((x+.5)*w/32), never exactly on a texel edge
        for n in (r['w'], r['h']):
            for x in range(32):
                f = (x + 0.5) * n / 32
                if abs(f - round(f)) < 1 / 128: bad += 1; print(r['name'], 'pixel on a texel edge', x)
    return bad


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    global R
    if '--k03' in a: R = K03
    assert len(R) <= 16 and len({r['name'] for r in R}) == len(R)
    bad = selfcheck()
    lines = []
    for r in R:
        if 'filter=linear' in r['args']:
            lines.append('%-10s %s\n    Q: %s\n    expect: none (bilinear, clamp: data)' % (r['name'], r['args'], r['q'])); continue
        lines.append('%-10s %s\n    Q: %s\n    pitch: tight %d bytes/row (vendor rowPitch in TEXLAYOUT)\n    expect (texel rows, RRGGBBAA):\n%s' % (
            r['name'], r['args'], r['q'], r['w'] * FMT[r['fmt']][0], '\n'.join('      ' + p for p in picture(r))))
    summ = '%d runs, self-check %d bad' % (len(R), bad)
    if a[0] == '--list': print('\n'.join(lines)); print(summ); return 1 if bad else 0
    out = os.path.abspath(a[0]); spv = '--spv' in a
    td = os.path.join(out, 'push', 'tex'); os.makedirs(td, exist_ok=True)
    with open(os.path.join(out, 'jobs.txt'), 'w') as j:
        for r in R:
            d = os.path.join(td, r['name'])
            if os.path.isdir(d): shutil.rmtree(d)
            os.makedirs(d)
            for fn, src, st in (('tri.vert', r['vert'], 'vert'), ('tri.frag', r['frag'], 'frag')):
                open(os.path.join(d, fn), 'w').write(src)
                if spv:
                    p = subprocess.run([GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o',
                                        os.path.join(d, fn + '.spv')], capture_output=True, text=True)
                    if p.returncode: bad += 1; print('COMPILE FAIL', r['name'], fn, p.stderr.strip())
            j.write('%s %s %s dir=tex/%s\n' % (r['name'], r['mode'], r['args'], r['name']))
    open(os.path.join(out, 'plan.txt'), 'w').write(__doc__ + '\n' + '\n'.join(lines) + '\n' + summ + '\n')
    print(summ)
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
