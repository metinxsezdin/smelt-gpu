#!/usr/bin/env python3
"""Capture batch capfmt (prepared 2026-12-18, NOT run): the colour formats the home-screen pipelines need and
runtime-floor.json lacks (INTEGRATION-NOTES progcache b1825ee: 50 pipelines A2R10G10B10 colour target, 2 blending on
R32Float). captri19 (+ fmt0=a2r10/a2b10, expclr=, fmtq=, fmtchk=), va mode.
  q_formats        fmtq=1: FORMATQ lines (optimal/linear/buffer features, COLOR_ATTACHMENT and _BLEND bits) of
                   A2R10G10B10, A2B10G10R10, R32_SFLOAT, R8G8B8A8; no device, no draw
  <f>_o1 / <f>_o2  clear + two opaque draws (top-left quadrant, right half): three colour values per job, six per format
  <f>_pmclr        premultiplied over (One, 1-SA) straight onto the clear
  <f>_pmdraw       premultiplied over onto an opaque first draw
  r32f_add         R32F additive (One, One) over an opaque first draw, 0.25 + 0.5
Every draw job has fmtchk=1: if the vendor reports no COLOR_ATTACHMENT (or _BLEND) bit for the format the run prints
RESULT SKIP and exits 0 before creating a device. Expected words use the Vulkan PACK32 bit layouts
(A2R10G10B10: B 0-9, G 10-19, R 20-29, A 30-31; A2B10G10R10: R 0-9, G 10-19, B 20-29, A 30-31), unorm = round(x * (2^n - 1)),
blend in float on the quantised destination; tol=1 per field.
usage: gencapfmt.py OUTDIR   (OUTDIR must not exist; compiles the SPIR-V with the NDK glslc)
"""
import hashlib, os, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G

def fb(x): return struct.unpack('<I', struct.pack('<f', x))[0]
def un(x, n):
    m = (1 << n) - 1; v = min(max(x, 0.0), 1.0) * m
    if abs(v - int(v) - 0.5) < 0.05: raise SystemExit('value %g too near a rounding midpoint' % x)
    return int(v + 0.5)
def pack(f, c):  # c = R,G,B,A floats
    r, g, b, a = un(c[0], 10), un(c[1], 10), un(c[2], 10), un(c[3], 2)
    return (b | g << 10 | r << 20 | a << 30) if f == 'a2r10' else (r | g << 10 | b << 20 | a << 30)
def deq(c): return [un(v, 10) / 1023 for v in c[:3]] + [un(c[3], 2) / 3]
def pm(s, d): return [s[i] + d[i] * (1 - s[3]) for i in range(4)]
def q(c): return ','.join('%g' % v for v in c)

FV = G.frag([(0, 'vec4')], 'o = p.c;')
FF = G.frag([(0, 'float')], 'o = p.c.r;')
J = [('q_formats', 'fmtq=1', FV, 'RESULT QUERY; FORMATQ lines for A2R10G10B10, A2B10G10R10, R32_SFLOAT, R8G8B8A8 (no prediction of the bits)')]
C1, C2 = (0.1, 0.6, 0.9, 1.0), (0.0, 0.0, 0.0, 0.0)
for f in ('a2r10', 'a2b10'):
    b = 'fmt0=%s fmtchk=1 size=32 tol=1' % f
    for nm, clr, d1, d2 in (('o1', C1, (0.25, 0.75, 0.3, 0.3), (0.9, 0.1, 0.6, 0.7)), ('o2', C2, (1.0, 1.0, 1.0, 1.0), (0.6, 0.3, 0.1, 0.0))):
        J.append(('%s_%s' % (f, nm), b + ' draws=2 pos=1 pos2=3 fclr=%s fcol=%s fcol2=%s expclr=0x%08x expect1=0x%08x expect=0x%08x' % (
            q(clr), q(d1), q(d2), pack(f, clr), pack(f, d1), pack(f, d2)), FV,
            'clear 0x%08x, top-left quadrant 0x%08x, right half 0x%08x (or RESULT SKIP if no COLOR_ATTACHMENT bit)' % (pack(f, clr), pack(f, d1), pack(f, d2))))
    s = (0.3, 0.15, 0.45, 0.5); r = pm(s, deq(C1))
    J.append(('%s_pmclr' % f, b + ' pos=0 blend=3 fclr=%s fcol=%s expclr=0x%08x expect=0x%08x' % (q(C1), q(s), pack(f, C1), pack(f, r)), FV,
              'inside 0x%08x, outside 0x%08x (or RESULT SKIP if no _BLEND bit)' % (pack(f, r), pack(f, C1))))
    o, s = (0.3, 0.6, 0.9, 1.0), (0.2, 0.05, 0.15, 0.25); r = pm(s, deq(o))
    J.append(('%s_pmdraw' % f, b + ' pos=2 draws=2 pos2=0 blend=3 fclr=%s fcol=%s fcol2=%s expclr=0x%08x expect1=0x%08x expect=0x%08x' % (
        q(C1), q(o), q(s), pack(f, C1), pack(f, o), pack(f, r)), FV,
        'draw-2 pixels 0x%08x, rest 0x%08x (or RESULT SKIP if no _BLEND bit)' % (pack(f, r), pack(f, o))))
J.append(('r32f_add', 'fmt0=r32f fmtchk=1 size=32 pos=2 draws=2 pos2=0 fcol=0.25,0,0,1 fcol2=0.5,0,0,1 blend=2 expclr=0 expect1=0x%08x expect=0x%08x' % (fb(0.25), fb(0.75)),
          FF, 'draw-2 pixels 0x%08x (0.75), rest 0x%08x (0.25) (or RESULT SKIP if R32_SFLOAT has no _BLEND bit)' % (fb(0.75), fb(0.25))))


def main():
    if len(sys.argv) != 2: print(__doc__); return 1
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    bad = 0
    for n, args, fr, p in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', fr, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            r = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
            if r.returncode: bad += 1; print('COMPILE FAIL', n, fn, r.stderr.strip())
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'pred.txt'), 'w') as pl:
        j.write('# capfmt: A2R10G10B10 / A2B10G10R10 colour targets + R32F blend (pvr/sh/gencapfmt.py)\n')
        for n, args, fr, p in J:
            j.write('%s va %s dir=tex/%s\n' % (n, args, n)); pl.write('%s %s%s\n' % (n, '' if n == 'q_formats' else 'RESULT PASS; ', p))
    h = hashlib.sha256(open(os.path.join(out, 'pred.txt'), 'rb').read()).hexdigest()
    open(os.path.join(out, 'pred.sha256'), 'w').write('%s  pred.txt\n' % h)
    print('%d runs, %d compile failures, pred sha256 %s' % (len(J), bad, h)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
