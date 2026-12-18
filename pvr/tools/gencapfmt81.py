#!/usr/bin/env python3
"""Capture batch capfmt81 (prepared 2026-12-18, NOT run): colour target MTLPixelFormat 81 = BGRA8Unorm_sRGB
(smelt/tools/m0_census.py table; run1 census: c0 BGRA8Unorm_sRGB/memoryless/clear/resolve/x2, shadow run 3 refusal
"shape-c0-format: c0 format 81", 40 passes). Vulkan twin VK_FORMAT_B8G8R8A8_SRGB through captri19 fmt0=bgra8srgb, va mode.
  srgb_o1 / srgb_o2  clear + two opaque draws: the sRGB encode of six colour values
  srgb_pmclr         premultiplied over (One, 1-SA) onto the clear (blend in linear: decode dst, blend, encode)
  srgb_pmdraw        premultiplied over onto an opaque first draw
fmtchk=1: no COLOR_ATTACHMENT(/_BLEND) bit -> RESULT SKIP, exit 0, no device. Expected words = memory bytes B,G,R,A;
colour bytes round(255*enc(x)) with the IEC 61966-2-1 curve, alpha linear; tol=1 per byte.
Not covered: 2x MSAA + resolve and memoryless (captri19 has 1 sample only).
usage: gencapfmt81.py OUTDIR   (OUTDIR must not exist; compiles the SPIR-V with the NDK glslc)
"""
import hashlib, os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'sh'))
import gencap10 as G

def enc(x): return 12.92 * x if x <= 0.0031308 else 1.055 * x ** (1 / 2.4) - 0.055
def dec(v): return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
def by(v):
    t = min(max(v, 0.0), 1.0) * 255
    if abs(t - int(t) - 0.5) < 0.05: raise SystemExit('value %g (byte %.3f) too near a rounding midpoint' % (v, t))
    return int(t + 0.5)
def bytes4(c): return [by(enc(c[0])), by(enc(c[1])), by(enc(c[2])), by(c[3])]  # R,G,B,A stored
def word(c): r, g, b, a = bytes4(c); return b | g << 8 | r << 16 | a << 24
def deq(c): r, g, b, a = bytes4(c); return [dec(r / 255), dec(g / 255), dec(b / 255), a / 255]
def pm(s, d): return [s[i] + d[i] * (1 - s[3]) for i in range(4)]
def q(c): return ','.join('%g' % v for v in c)

FV = G.frag([(0, 'vec4')], 'o = p.c;')
B = 'fmt0=bgra8srgb fmtchk=1 size=32 tol=1'
C1, C2 = (0.1, 0.6, 0.9, 1.0), (0.0, 0.0, 0.0, 0.0)
J = []
for nm, clr, d1, d2 in (('o1', C1, (0.25, 0.75, 0.35, 0.4), (0.9, 0.12, 0.6, 0.72)), ('o2', C2, (1.0, 1.0, 1.0, 1.0), (0.6, 0.3, 0.02, 0.0))):
    J.append(('srgb_' + nm, B + ' draws=2 pos=1 pos2=3 fclr=%s fcol=%s fcol2=%s expclr=0x%08x expect1=0x%08x expect=0x%08x' % (
        q(clr), q(d1), q(d2), word(clr), word(d1), word(d2)),
        'clear 0x%08x, top-left quadrant 0x%08x, right half 0x%08x (or RESULT SKIP)' % (word(clr), word(d1), word(d2))))
s = (0.35, 0.15, 0.45, 0.5); r = pm(s, deq(C1))
J.append(('srgb_pmclr', B + ' pos=0 blend=3 fclr=%s fcol=%s expclr=0x%08x expect=0x%08x' % (q(C1), q(s), word(C1), word(r)),
          'inside 0x%08x, outside 0x%08x (or RESULT SKIP if no _BLEND bit)' % (word(r), word(C1))))
o, s = (0.35, 0.6, 0.9, 1.0), (0.2, 0.05, 0.15, 0.25); r = pm(s, deq(o))
J.append(('srgb_pmdraw', B + ' pos=2 draws=2 pos2=0 blend=3 fclr=%s fcol=%s fcol2=%s expclr=0x%08x expect1=0x%08x expect=0x%08x' % (
    q(C1), q(o), q(s), word(C1), word(o), word(r)), 'draw-2 pixels 0x%08x, rest 0x%08x (or RESULT SKIP)' % (word(r), word(o))))


def main():
    if len(sys.argv) != 2: print(__doc__); return 1
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    bad = 0
    for n, args, p in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', FV, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            import subprocess
            r = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
            if r.returncode: bad += 1; print('COMPILE FAIL', n, fn, r.stderr.strip())
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'pred.txt'), 'w') as pl:
        j.write('# capfmt81: BGRA8Unorm_sRGB (MTLPixelFormat 81) colour target via B8G8R8A8_SRGB (pvr/tools/gencapfmt81.py)\n')
        for n, args, p in J:
            j.write('%s va %s dir=tex/%s\n' % (n, args, n)); pl.write('%s RESULT PASS; %s\n' % (n, p))
    h = hashlib.sha256(open(os.path.join(out, 'pred.txt'), 'rb').read()).hexdigest()
    open(os.path.join(out, 'pred.sha256'), 'w').write('%s  pred.txt\n' % h)
    print('%d runs, %d compile failures, pred sha256 %s' % (len(J), bad, h)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
