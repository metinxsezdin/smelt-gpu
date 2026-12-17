#!/usr/bin/env python3
"""Batch capintr2 (prepared 2026-12-18, NOT run): the follow-up of capintr (INTR-NOTES / BACKEND-NOTES 2026-12-18
"next capture"). Six fit runs, one op each, other channels 1.0; every run va mode, captri = the fixed capintr/push/captri
(sha256 ef44ca69...), own GLSL only (NDK glslc), same vertex setup as gencapintr.py.
  s_sqrt / s_rsqrt : sqrt(c.x) and inversesqrt(c.x) of the SAME lane, one output channel (R) each -> separates the 0x1a forms
  s_dfdx / s_dfdy  : dFdx(l.x) and dFdy(l.x), l.x = 4x + 8y (NDC) so the slopes differ: dFdx = 0.25, dFdy = 0.5 -> separates
                     the direction bit (the pictures differ: R = 0x40 vs 0x80)
  s_dot2zw         : dot(a.zw, b.zw) alone (varying registers above 7 if a = regs 1-4, b = 5-8)
  s_dotord         : dot of inexact-sum terms: e = (2^24, -2^24, 0.5, .), g = 1: products exact, sums are not; the order of
                     accumulation shows in the picture (R: lanes x,y,z; G: lanes z,x,y; see predictions)
usage: gencapintr2.py CAPDIR --push-from SP/capintr/push ; then runcap.py CAPDIR --list (no adb here).
"""
import hashlib, math, os, shutil, subprocess, sys

GLSLC = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/shader-tools/darwin-x86_64/glslc')
HERE = os.path.dirname(os.path.abspath(__file__))
TRI_VERT = open(os.path.join(HERE, 'tri.vert')).read()
VERT = TRI_VERT.replace('vec2 c = p.v', 'vec2 cc = p.v').replace('(c.y + 1.0)', '(cc.y + 1.0)')
VERT = VERT.replace('void main() {\n', ''.join('layout(location = %d) out vec4 %s;\n' % (i, n) for i, n in enumerate('abcleg'))
                    + 'void main() {\n', 1)
VERT = VERT.replace('  gl_Position = vec4(c.x, y, 0.5, 1.0);\n',
                    '  gl_Position = vec4(cc.x, y, 0.5, 1.0);\n  float k = float(p.n);\n'
                    '  a = vec4(0.5, 0.25, 0.125, 0.375) * k;\n  b = vec4(0.75, 0.5, 0.25, 0.125) * k;\n'
                    '  c = vec4(4.0, 16.0, 0.0625, 2.25) * k;\n'
                    '  l = vec4(4.0 * cc.x + 8.0 * y, 4.0 * y, 4.0 * (cc.x + y), 0.0) * k;\n'
                    '  e = vec4(16777216.0, -16777216.0, 0.5, 0.0) * k;\n  g = vec4(1.0) * k;\n', 1)
assert 'out vec4 g' in VERT and 'g = vec4(1.0)' in VERT and 'cc.x, y, 0.5' in VERT
FH = ('#version 450\n' + ''.join('layout(location = %d) in vec4 %s;\n' % (i, n) for i, n in enumerate('abcleg'))
      + 'layout(location = 0) out vec4 o;\n')


def unorm(x): return int(math.floor(min(1.0, max(0.0, x)) * 255 + 0.5))
def word(v): return sum(unorm(x) << 8 * i for i, x in enumerate(v))


A, B = (0.5, 0.25, 0.125, 0.375), (0.75, 0.5, 0.25, 0.125)
RUNS = []   # (name, frag body, values, prediction text)


def run(n, body, vals, pred): RUNS.append((n, FH + 'void main() {\n  o = %s;\n}\n' % body, vals, pred))


# c.x = 4: sqrt = 2 (scaled by 0.25 so it fits), rsqrt = 0.5. Same lane, same channel R; G, B, A = 1.0.
run('s_sqrt', 'vec4(sqrt(c.x) * 0.25, 1.0, 1.0, 1.0)', [0.5, 1, 1, 1],
    'one 0x1a-form group (sqrt) on c.x + one scale mul by 0.25; no rsqrt form. Its bits 17-18 are the sqrt value seen in '
    'capintr i_sqrt (01 predicted); R = 0x80.')
run('s_rsqrt', 'vec4(inversesqrt(c.x), 1.0, 1.0, 1.0)', [0.5, 1, 1, 1],
    'one 0x1a-form group (rsqrt) on c.x, no scale mul; differs from s_sqrt in the 0x1a bits 17-18 (rsqrt value 10 predicted, '
    'capintr showed 01 and 10 among the four groups); R = 0x80. Any extra 2-word 0x1a groups seen in capintr i_sqrt '
    'appear here too if they are Newton/refinement steps (then they belong to that op).')
# l.x = 4x + 8y with x, y NDC, 32x32 target: per pixel dx = dy = 1/16 NDC -> dFdx = 0.25, dFdy = 0.5 (Vulkan y down).
run('s_dfdx', 'vec4(dFdx(l.x), 1.0, 1.0, 1.0)', [0.25, 1, 1, 1],
    'one derivative group with the x select; R = 0x40.')
run('s_dfdy', 'vec4(dFdy(l.x), 1.0, 1.0, 1.0)', [0.5, 1, 1, 1],
    'same group shape as s_dfdx, differing in the direction bit; R = 0x80 (0x00 would mean dFdy < 0).')
run('s_dot2zw', 'vec4(dot(a.zw, b.zw), 1.0, 1.0, 1.0)', [A[2] * B[2] + A[3] * B[3], 1, 1, 1],
    'mul + fma (or a 2-lane dot group), sources a.z a.w b.z b.w = the varying registers above 7 if a = 1-4, b = 5-8; '
    'R = 0.078125 -> 0x14.')
# products 2^24, -2^24, 0.5 exact; sums in f32: (p0+p1)+p2 = 0.5, any order that adds p2 before the cancel gives 0.
# R lanes (x,y,z): forward chain -> 0.5 (0x80). G lanes (z,x,y): forward chain -> 0, reversed (start at the last lane) -> 0.5.
run('s_dotord', 'vec4(dot(e.xyz, g.xyz), dot(e.zxy, g.zxy), 1.0, 1.0)', [0.5, 0.0, 1, 1],
    'PREDICTION: forward accumulation (first lane first, mul then fma chain, as the shared-chain capintr i_dot suggests): '
    'R = 0.5 (0x80), G = 0 -> word 0xffff0080. R = 0 and G = 0.5 would mean reversed order; R = G = 0 a tree/pairwise '
    'sum or products added with p2 first.')


def main():
    if len(sys.argv) != 4 or sys.argv[2] != '--push-from': raise SystemExit(__doc__)
    cap, pf = sys.argv[1], sys.argv[3]
    if os.path.exists(cap + '/out'): raise SystemExit('out/ exists: batch already run')
    os.makedirs(cap + '/push/tex', exist_ok=True)
    for f in ('captri', 'vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy2(os.path.join(pf, f), cap + '/push/' + f)
    bad = 0
    with open(cap + '/jobs.txt', 'w') as j, open(cap + '/pred.txt', 'w') as p:
        j.write('# capintr2 runs (sh/gencapintr2.py); predictions frozen in pred.txt + pred.sha256 before any run\n')
        p.write('capintr2 predictions (written 2026-12-18 before any run). PASS = every covered pixel = expect +-1.\n')
        for n, fs, vals, pred in RUNS:
            d = cap + '/push/tex/' + n; os.makedirs(d, exist_ok=True)
            for fn, s, st in (('tri.vert', VERT, 'vert'), ('tri.frag', fs, 'frag')):
                open(d + '/' + fn, 'w').write(s)
                q = subprocess.run([GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, d + '/' + fn, '-o', d + '/' + fn + '.spv'],
                                   capture_output=True, text=True)
                if q.returncode: bad += 1; print(n, fn, q.stderr.strip())
            e = word(vals)
            j.write('%s va tol=1 colour=0xc3965a21 expect=0x%08x dir=tex/%s\n' % (n, e, n))
            p.write('%s expect=0x%08x values=%s\n  program: %s\n' % (n, e, ' '.join('%g' % v for v in vals), pred))
    h = hashlib.sha256(open(cap + '/pred.txt', 'rb').read()).hexdigest()
    open(cap + '/pred.sha256', 'w').write(h + '  pred.txt\n')
    print(len(RUNS), 'runs', bad, 'compile failures, pred.txt sha256', h)
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
