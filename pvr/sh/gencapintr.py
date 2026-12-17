#!/usr/bin/env python3
"""Batch capintr (prepared 2026-12-18, NOT run): fragment encodings the compiler still refuses (INTR-NOTES 2/7,
compiler/BACKEND-NOTES 2026-12-18): dot2/3/4 of two varyings, sqrt/rsqrt f32+f16, dFdx/dFdy/fwidth f32+f16,
half uniform from a buffer at byte offsets 0/2/6 (+4 blind), ushort buffer load -> float, varying f32 -> f16 -> f32.
Own GLSL only; captri = captri12x (the capff2 build, sha256 d02caf8c...), every run va mode, one constant colour.

usage: gencapintr.py CAPDIR --push-from SP/capff2/push
    writes CAPDIR/{jobs.txt,pred.txt,push/tex/<name>/...} (fit) and CAPDIR/blind/{same} (blind); prints sha256 of the
    two pred.txt files. Then runcap.py CAPDIR --list (and CAPDIR/blind --list); no adb here.

Vertex shader = sh/tri.vert (positions from gl_VertexIndex, push v[3], n) plus four varyings, each multiplied by
float(p.n) (= 1 at run time, not foldable by the compiler, so no varying becomes a fragment constant):
  a = 0.5 0.25 0.125 0.375   b = 0.75 0.5 0.25 0.125   c = 4 16 0.0625 2.25   l = 4x, 4y, 4(x+y), 0 (x, y = NDC)
W = H = 32, so d(NDC)/pixel = 1/16 and dFdx(l.x) = dFdy(l.y) = 0.25 (Vulkan: NDC y grows with framebuffer y),
fwidth(l.z) = 0.5. f16 forms convert the f32 varying with float16_t() (no 16-bit varyings: storageInputOutput16 off).
captri12x: ubo=1 = uniform buffer binding 3 (fragment): bytes 0..7 zero, float 0.5 at bytes 16 and 32
(ubox/uboy defaults); u1h/u1hoff writes one half; need16=1 enables uniformAndStorageBuffer16BitAccess (exit 7 if absent).
uchar loads are NOT in this batch: captri12x never enables 8-bit storage (shaderInt8 = 0).
"""
import hashlib, math, os, shutil, struct, subprocess, sys

GLSLC = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/shader-tools/darwin-x86_64/glslc')
HERE = os.path.dirname(os.path.abspath(__file__))
TRI_VERT = open(os.path.join(HERE, 'tri.vert')).read()
VERT = TRI_VERT.replace('void main() {\n', 'layout(location = 0) out vec4 a;\nlayout(location = 1) out vec4 b;\n'
                        'layout(location = 2) out vec4 c;\nlayout(location = 3) out vec4 l;\nvoid main() {\n', 1)
VERT = VERT.replace('  gl_Position = vec4(c.x, y, 0.5, 1.0);\n',
                    '  gl_Position = vec4(c.x, y, 0.5, 1.0);\n  float k = float(p.n);\n'
                    '  a = vec4(0.5, 0.25, 0.125, 0.375) * k;\n  b = vec4(0.75, 0.5, 0.25, 0.125) * k;\n'
                    '  c = vec4(4.0, 16.0, 0.0625, 2.25) * k;\n  l = vec4(4.0 * c.x, 4.0 * y, 4.0 * (c.x + y), 0.0) * k;\n', 1)
assert 'out vec4 l' in VERT and 'l = vec4' in VERT
# the base tri.vert names its corner `c`; rename the local so it does not shadow the varying c
VERT = VERT.replace('vec2 c = p.v', 'vec2 cc = p.v').replace('(c.y + 1.0)', '(cc.y + 1.0)').replace('vec4(c.x, y', 'vec4(cc.x, y') \
           .replace('4.0 * c.x', '4.0 * cc.x').replace('(c.x + y)', '(cc.x + y)')
FH = ('#version 450\n#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require\n'
      '#extension GL_EXT_shader_16bit_storage : require\n'
      'layout(location = 0) in vec4 a;\nlayout(location = 1) in vec4 b;\nlayout(location = 2) in vec4 c;\n'
      'layout(location = 3) in vec4 l;\nlayout(location = 0) out vec4 o;\n')
H = lambda x: float(struct.unpack('<e', struct.pack('<e', x))[0])
def hbits(x): return struct.unpack('<H', struct.pack('<e', x))[0]
def unorm(x): return int(math.floor(min(1.0, max(0.0, x)) * 255 + 0.5))
def word(v): return sum(unorm(x) << 8 * i for i, x in enumerate(v))


def ubo(members):
    return 'layout(std140, set = 0, binding = 3) uniform U {\n%s} u;\n' % ''.join(
        '  layout(offset = %d) %s %s;\n' % (o, t, n) for o, t, n in members)


RUNS = []   # (name, blind, frag, args, values, word prediction)


def run(n, body, vals, pred, args='', blind=False, decl=''):
    RUNS.append((n, blind, FH + decl + 'void main() {\n  o = %s;\n}\n' % body, args, vals, pred))


A, B, C = (0.5, 0.25, 0.125, 0.375), (0.75, 0.5, 0.25, 0.125), (4, 16, 0.0625, 2.25)
dot = lambda x, y: sum(p * q for p, q in zip(x, y))
F16 = 'float16_t'
# ---- dot (lane order / accumulation): one dot per channel, operands from two different varyings ----
run('i_dot', 'vec4(dot(a.xy, b.xy), dot(a.xyz, b.xyz), dot(a, b), 1.0)',
    [dot(A[:2], B[:2]), dot(A[:3], B[:3]), dot(A, B), 1.0],
    'R: 1 mul + 1 fma (or one 2-lane dot group); G: mul + 2 fma chain; B: mul + 3 fma chain (or dot groups: the B/C '
    'source fields name a.x..a.w / b.x..b.w varying registers, lane order = accumulation order). No sqrt/derivative words.')
run('xb_dot', 'vec4(dot(a.zw, b.yx), dot(a.wzy, b.xzw), dot(b, b), 1.0)',
    [dot((A[2], A[3]), (B[1], B[0])), dot((A[3], A[2], A[1]), (B[0], B[2], B[3])), dot(B, B), 1.0],
    'same group kinds and counts as i_dot (2, 3, 4 terms); only the register/lane source fields differ, in the order '
    'the fit rule gives; dot(b, b) = the same register in both operands.', blind=True)
# ---- sqrt / rsqrt ----
run('i_sqrt', 'vec4(sqrt(c.z), inversesqrt(c.x), sqrt(a.y), inversesqrt(c.y))', [0.25, 0.5, 0.5, 0.25],
    'four one-word 0x1a-form groups (INTR-NOTES 7 [guess n=5]): bits 17-18 = 01 for sqrt (R, B), 11 for rsqrt (G, A); '
    'no Newton steps; source field = c.z, c.x, a.y, c.y varying registers.')
run('i_sqrt16', 'vec4(sqrt(%s(c.z)), inversesqrt(%s(c.x)), sqrt(%s(a.y)), inversesqrt(%s(c.y)))' % ((F16,) * 4),
    [H(0.25), H(0.5), H(0.5), H(0.25)],
    'as i_sqrt plus f32->f16 converts (or an f16-half select bit on the same 0x1a words); results packed f16 before the '
    'output; sqrt/rsqrt words differ from i_sqrt only in a precision/half bit.')
# ---- derivatives ----
run('i_deriv', 'vec4(dFdx(l.x), dFdy(l.y), fwidth(l.z), 1.0)', [0.25, 0.25, 0.5, 1.0],
    'dFdx / dFdy: one group each with an x/y select bit (no capture yet); fwidth = |dFdx| + |dFdy| = two derivative '
    'groups + abs-add (or one fwidth group). G = 0x40 means dFdy > 0 (Vulkan y down); G = 0 would be a negative dFdy.')
run('i_deriv16', 'vec4(dFdx(%s(l.x)), dFdy(%s(l.y)), fwidth(%s(l.z)), 1.0)' % ((F16,) * 3), [0.25, 0.25, 0.5, 1.0],
    'as i_deriv on converted f16 values: same derivative words with the f16 bit, plus the converts.')
run('xb_f16', 'vec4(fwidth(%s(l.x)), dFdy(l.z), inversesqrt(%s(c.x)), sqrt(%s(a.y)))' % ((F16,) * 3),
    [0.25, 0.25, 0.5, 0.5],
    'f16 fwidth (fit i_deriv16 form), f32 dFdy of l.z (fit i_deriv form, source l.z), f16 rsqrt and f16 sqrt '
    '(fit i_sqrt16 forms).', blind=True)
# ---- 16-bit memory: half uniform at offsets 0 / 2 / 6 (fit), 4 (blind); ushort at byte 34 / 18 (high half of 0.5f) ----
US = 0x3f00 / 65536.0      # = 0.24609375, exact
for n, off, hv, uoff, blind in (('m16_o0', 0, 0.375, 34, False), ('m16_o2', 2, 0.625, 34, False),
                                ('m16_o6', 6, 0.75, 34, False), ('xm16_o4', 4, 0.875, 18, True)):
    decl = ubo([(off, F16, 'h'), (uoff, 'uint16_t', 's')])
    run(n, 'vec4(float(u.h), float(uint(u.s)) * (1.0 / 65536.0), float(%s(a.z)), 1.0)' % F16, [hv, US, 0.125, 1.0],
        'a uniform load of a 16-bit half at byte %d (offset field in halves or bytes: %d vs %d; or a 32-bit load of '
        'word %d + a half select) + f16->f32 convert; a 16-bit ushort load at byte %d + u16->f32 convert + mul by '
        '2^-16; a.z f32->f16->f32 = two convert groups (or one round-to-f16 bit). Half 0x%04x.'
        % (off, off // 2, off, off // 4, uoff, hbits(hv)), args='ubo=1 need16=1 u1h=%g u1hoff=%d' % (hv, off), blind=blind, decl=decl)


def build(capdir, pushfrom, runs, label):
    os.makedirs(capdir + '/push/tex', exist_ok=True)
    for f in ('captri', 'vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy2(os.path.join(pushfrom, f), capdir + '/push/' + f)
    bad = 0
    with open(capdir + '/jobs.txt', 'w') as j, open(capdir + '/pred.txt', 'w') as p:
        j.write('# capintr %s runs (sh/gencapintr.py); predictions frozen in pred.txt + pred.sha256 before any run\n' % label)
        p.write('capintr %s predictions (written 2026-12-18 before any run). PASS = every covered pixel = expect +-1.\n' % label)
        for n, blind, fs, args, vals, pred in runs:
            d = capdir + '/push/tex/' + n; os.makedirs(d, exist_ok=True)
            for fn, s, st in (('tri.vert', VERT, 'vert'), ('tri.frag', fs, 'frag')):
                open(d + '/' + fn, 'w').write(s)
                q = subprocess.run([GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, d + '/' + fn, '-o', d + '/' + fn + '.spv'],
                                   capture_output=True, text=True)
                if q.returncode: bad += 1; print(n, fn, q.stderr.strip())
            e = word(vals)
            j.write(('%s va %s tol=1 colour=0xc3965a21 expect=0x%08x dir=tex/%s\n' % (n, args, e, n)).replace('va  ', 'va '))
            p.write('%s expect=0x%08x values=%s\n  program: %s\n' % (n, e, ' '.join('%g' % v for v in vals), pred))
    h = hashlib.sha256(open(capdir + '/pred.txt', 'rb').read()).hexdigest()
    open(capdir + '/pred.sha256', 'w').write(h + '  pred.txt\n')
    print(label, len(runs), 'runs', bad, 'compile failures, pred.txt sha256', h)
    return bad


def main():
    if len(sys.argv) != 4 or sys.argv[2] != '--push-from': raise SystemExit(__doc__)
    cap, pf = sys.argv[1], sys.argv[3]
    if os.path.exists(cap + '/out') or os.path.exists(cap + '/blind/out'): raise SystemExit('out/ exists: batch already run')
    bad = build(cap, pf, [r for r in RUNS if not r[1]], 'FIT') + build(cap + '/blind', pf, [r for r in RUNS if r[1]], 'BLIND')
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
