#!/usr/bin/env python3
"""Batch capintr3 (prepared 2026-12-18, NOT run): sweep follow-up of capintr / capintr2 / capm16s. One variable per run,
each field in >= 3 values (counting the capintr2 runs where noted). captri = capintr/push/captri (sha256 ef44ca69...),
own GLSL only (NDK glslc), vertex setup as gencapintr2.py with own varyings.
  sqrt/rsqrt : q_sqrt_{y,z} lane sweep in R (+ capintr2 s_sqrt lane x); q_sqrt_x{G,B} channel sweep (+ s_sqrt R);
               q_rsq_{y,z,w} lane sweep in R (+ s_rsqrt x); q_sqrt_h = f16 sqrt of c.y
  dFdx/dFdy  : d_dx_{y,z}, d_dy_{y,z} (+ capintr2 s_dfdx/s_dfdy on l.x); slopes differ per lane; d_fw_{x,y,z} fwidth
  f16 cvt    : h_slot{0,8,20}: half uniform (0.375) at byte 0/8/20 + float 0.5 at byte 16 (two uniforms, the half lands in
               distinct shared-register slots); h_vary_{x,y,z}: float(float16_t(a.lane))
  dot regs   : t_dot_{mq,qs,rs}: dot3 of two of four live varyings m,q,r,s (placements differ)
usage: gencapintr3.py CAPDIR --push-from SP/capintr/push ; then runcap.py CAPDIR --list (no adb here).
"""
import hashlib, os, shutil, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gencapintr import GLSLC, F16, ubo, word

HERE = os.path.dirname(os.path.abspath(__file__))
NAMES = 'abclmqrs'
VERT = open(os.path.join(HERE, 'tri.vert')).read()
VERT = VERT.replace('vec2 c = p.v', 'vec2 cc = p.v').replace('(c.y + 1.0)', '(cc.y + 1.0)')
VERT = VERT.replace('void main() {\n', ''.join('layout(location = %d) out vec4 %s;\n' % (i, n) for i, n in enumerate(NAMES))
                    + 'void main() {\n', 1)
VERT = VERT.replace('  gl_Position = vec4(c.x, y, 0.5, 1.0);\n',
                    '  gl_Position = vec4(cc.x, y, 0.5, 1.0);\n  float k = float(p.n);\n'
                    '  a = vec4(0.5, 0.25, 0.125, 0.375) * k;\n  b = vec4(0.75, 0.5, 0.25, 0.125) * k;\n'
                    '  c = vec4(4.0, 16.0, 0.0625, 2.25) * k;\n'
                    '  l = vec4(4.0 * cc.x + 8.0 * y, 8.0 * cc.x + 12.0 * y, 12.0 * cc.x + 4.0 * y, 0.0) * k;\n'
                    '  m = vec4(0.5, 0.25, 0.125, 0.375) * k;\n  q = vec4(0.75, 0.5, 0.25, 0.125) * k;\n'
                    '  r = vec4(0.25, 0.5, 0.75, 1.0) * k;\n  s = vec4(0.125, 0.25, 0.5, 0.75) * k;\n', 1)
assert 'cc.x, y, 0.5' in VERT and 's = vec4(0.125' in VERT
FH = ('#version 450\n#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require\n'
      '#extension GL_EXT_shader_16bit_storage : require\n'
      + ''.join('layout(location = %d) in vec4 %s;\n' % (i, n) for i, n in enumerate(NAMES))
      + 'layout(location = 0) out vec4 o;\n')
RUNS = []   # (name, frag, job args, values, prediction)


def run(n, body, vals, pred, args='', decl=''):
    RUNS.append((n, FH + decl + 'void main() {\n  o = %s;\n}\n' % body, args, vals, pred))


C = dict(x=4.0, y=16.0, z=0.0625, w=2.25)
# ---- sqrt / rsqrt ----
for ln, sc in (('y', 0.125), ('z', 1.0)):
    v = C[ln] ** 0.5 * sc
    run('q_sqrt_' + ln, 'vec4(sqrt(c.%s) * %r, 1.0, 1.0, 1.0)' % (ln, sc), [v, 1, 1, 1],
        'sqrt group (0x1a form as capintr2 s_sqrt) with source lane c.%s%s; R = %g.'
        % (ln, ', + mul %g' % sc if sc != 1 else '', v))
for ch in (1, 2):
    vals = [1.0] * 4; vals[ch] = 0.5
    body = ['1.0'] * 4; body[ch] = 'sqrt(c.x) * 0.25'
    run('q_sqrt_x' + 'RGBA'[ch], 'vec4(%s)' % ', '.join(body), vals,
        'sqrt of c.x + mul 0.25 as s_sqrt, destination = output channel %s (the dest field moves); %s = 0.5.'
        % ('RGBA'[ch], 'RGBA'[ch]))
for ln, sc in (('y', 1.0), ('z', 0.125), ('w', 1.0)):
    v = C[ln] ** -0.5 * sc
    run('q_rsq_' + ln, 'vec4(inversesqrt(c.%s) * %r, 1.0, 1.0, 1.0)' % (ln, sc), [v, 1, 1, 1],
        'rsqrt group (form of capintr2 s_rsqrt) with source lane c.%s%s; R = %g.'
        % (ln, ', + mul %g' % sc if sc != 1 else '', v))
run('q_sqrt_h', 'vec4(float(sqrt(float16_t(c.y))) * 0.125, 1.0, 1.0, 1.0)', [0.5, 1, 1, 1],
    'f32->f16 convert of c.y, sqrt in f16 form (differs from q_sqrt_y in a type bit), f16->f32, mul 0.125; R = 0.5.')
# ---- derivatives: l = (4x+8y, 8x+12y, 12x+4y) NDC, 1/16 NDC per pixel -> dx = (.25,.5,.75), dy = (.5,.75,.25) ----
DX, DY = dict(x=0.25, y=0.5, z=0.75), dict(x=0.5, y=0.75, z=0.25)
for ln in 'yz':
    run('d_dx_' + ln, 'vec4(dFdx(l.%s), 1.0, 1.0, 1.0)' % ln, [DX[ln], 1, 1, 1],
        'one derivative group, x select (as s_dfdx), source lane l.%s; R = %g.' % (ln, DX[ln]))
    run('d_dy_' + ln, 'vec4(dFdy(l.%s), 1.0, 1.0, 1.0)' % ln, [DY[ln], 1, 1, 1],
        'one derivative group, y select (as s_dfdy), source lane l.%s; R = %g.' % (ln, DY[ln]))
for ln in 'xyz':
    v = (DX[ln] + DY[ln]) * 0.5
    run('d_fw_' + ln, 'vec4(fwidth(l.%s) * 0.5, 1.0, 1.0, 1.0)' % ln, [v, 1, 1, 1],
        'dFdx + dFdy groups of l.%s, two abs, add (or one fused fwidth form), mul 0.5; R = %g.' % (ln, v))
# ---- f16 convert 02868f23 ----
for off in (0, 8, 20):
    run('h_slot%d' % off, 'vec4(float(u.h), u.f, 1.0, 1.0)', [0.375, 0.5, 1, 1],
        'two uniform loads (half at byte %d, float 0.5 at byte 16) or both in shared registers; the f16->f32 convert '
        '(02868f23 family) reads the half from a different shared slot per run; R = 0x60, G = 0x80.' % off,
        args='ubo=1 need16=1 u1h=0.375 u1hoff=%d' % off, decl=ubo(sorted([(off, F16, 'h'), (16, 'float', 'f')])))
for ln, v in (('x', 0.5), ('y', 0.25), ('z', 0.125)):
    run('h_vary_' + ln, 'vec4(float(float16_t(a.%s)), 1.0, 1.0, 1.0)' % ln, [v, 1, 1, 1],
        'f32->f16 then f16->f32 of varying a.%s (the half->float word with a varying source lane); R = %g.' % (ln, v))
# ---- dot with operands in different varying registers ----
V = dict(m=(0.5, 0.25, 0.125, 0.375), q=(0.75, 0.5, 0.25, 0.125), r=(0.25, 0.5, 0.75, 1.0), s=(0.125, 0.25, 0.5, 0.75))
for x, y in (('m', 'q'), ('q', 's'), ('r', 's')):
    v = sum(V[x][i] * V[y][i] for i in range(3))
    run('t_dot_%s%s' % (x, y), 'vec4(dot(%s.xyz, %s.xyz), 1.0, 1.0, 1.0)' % (x, y), [v, 1, 1, 1],
        'mul + 2 fma (or dot group) on varyings %s, %s (locations %d, %d; register numbers depend on which varyings the '
        'compiler keeps, uncertain); R = %g.' % (x, y, NAMES.index(x), NAMES.index(y), v))
assert len(RUNS) <= 24


def main():
    if len(sys.argv) != 4 or sys.argv[2] != '--push-from': raise SystemExit(__doc__)
    cap, pf = sys.argv[1], sys.argv[3]
    if os.path.exists(cap + '/out'): raise SystemExit('out/ exists: batch already run')
    os.makedirs(cap + '/push/tex', exist_ok=True)
    for f in ('captri', 'vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy2(os.path.join(pf, f), cap + '/push/' + f)
    bad = 0
    with open(cap + '/jobs.txt', 'w') as j, open(cap + '/pred.txt', 'w') as p:
        j.write('# capintr3 runs (sh/gencapintr3.py); predictions frozen in pred.txt + pred.sha256 before any run\n')
        p.write('capintr3 predictions (written 2026-12-18 before any run). PASS = every covered pixel = expect +-1.\n')
        for n, fs, args, vals, pred in RUNS:
            d = cap + '/push/tex/' + n; os.makedirs(d, exist_ok=True)
            for fn, s, st in (('tri.vert', VERT, 'vert'), ('tri.frag', fs, 'frag')):
                open(d + '/' + fn, 'w').write(s)
                q = subprocess.run([GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, d + '/' + fn, '-o', d + '/' + fn + '.spv'],
                                   capture_output=True, text=True)
                if q.returncode: bad += 1; print(n, fn, q.stderr.strip())
            e = word(vals)
            j.write('%s va %stol=1 colour=0xc3965a21 expect=0x%08x dir=tex/%s\n' % (n, args + ' ' if args else '', e, n))
            p.write('%s expect=0x%08x values=%s\n  program: %s\n' % (n, e, ' '.join('%g' % v for v in vals), pred))
    h = hashlib.sha256(open(cap + '/pred.txt', 'rb').read()).hexdigest()
    open(cap + '/pred.sha256', 'w').write(h + '  pred.txt\n')
    print(len(RUNS), 'runs', bad, 'compile failures, pred.txt sha256', h)
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
