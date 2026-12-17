#!/usr/bin/env python3
"""Capture batch capst (prepared 2026-12-18, NOT run): draw/pass state smelt-cmd mtlstate.rs refuses (DRAWS-NOTES
2026-12-18) plus first-milestone needs. captri19 (rg8 texture + blend 7 erase added for this batch), va mode.
Each job varies one thing against its group's base. Groups:
  a  A8 (R8 + swizzle 000r) and RG8 sampled textures, linear and optimal (16x16 grad, check=tex)
  b  optimal BGRA8 and RGBA16F textures at 8, 16, 32 (grad, check=tex)
  c  colour 0 loadOp LOAD vs CLEAR at 32x32, 64x48, 780x1740 (whole-target draw)
  d  blending on the first draw of a pass (blend 3 / 1 alone, blend 3 on draw 2 as reference)
  e  R32F target: mask RGBA, mask R, mask R + additive (One/One), mask R + additive over a first opaque draw
  f  BGRA8 factor pairs: erase (Zero, 1-SA), (SrcColor, 1-SrcColor), (DstAlpha, Zero)
  g  premultiplied over (One, 1-SA) on RGBA16F, two source alphas
Predictions (pred.txt) are computed here independently of captri; captri's own RESULT line checks every pixel.
usage: gencapst.py OUTDIR   (OUTDIR must not exist; compiles the SPIR-V with the NDK glslc)
"""
import hashlib, os, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G

def fb(x): return struct.unpack('<I', struct.pack('<f', x))[0]
def hb(x): return struct.unpack('<H', struct.pack('<e', x))[0]
def by(w): return [w >> 8 * i & 255 for i in range(4)]
def wd(b): return sum((int(v) & 255) << 8 * i for i, v in enumerate(b))
def swaprb(w): return (w & 0xff00ff00) | (w >> 16 & 0xff) | (w & 0xff) << 16
CLR = 0xff400000  # R,G,B,A bytes of the clear (B 0x40, A 0xff)

def blend8(s, d, m):
    s = [c / 255 for c in by(s)]; d = [c / 255 for c in by(d)]; sa, da = s[3], d[3]; o = []
    for i in range(4):
        if m == 1: r = s[i] * sa + d[i] * (1 - sa) if i < 3 else s[i] + d[i] * (1 - sa)
        elif m == 3: r = s[i] + d[i] * (1 - sa)
        elif m == 4: r = s[i] * s[i] + d[i] * (1 - s[i]) if i < 3 else s[i]
        elif m == 5: r = s[i] * da if i < 3 else s[i]
        elif m == 7: r = d[i] * (1 - sa)
        o.append(int(min(r, 1) * 255 + 0.5))
    return wd(o)

def grad(x, y): return wd([(16 + 32 * x) & 255, (16 + 32 * y) & 255, (8 * x + 3 * y + 64) & 255, 255])
TEXF = lambda w, h: ('#version 450\nlayout(set = 0, binding = 0) uniform sampler2D s;\nlayout(location = 0) out vec4 o;\n'
                     'void main() { o = texture(s, gl_FragCoord.xy / vec2(%d.0, %d.0)); }\n' % (w, h))
FV = G.frag([(0, 'vec4')], 'o = p.c;')
FF = G.frag([(0, 'float')], 'o = p.c.r;')
J = []  # (name, args, frag, prediction)

for fmt, rd in (('a8', lambda t: wd([0, 0, 0, t & 255])), ('rg8', lambda t: (t & 0xffff) | 0xff000000)):
    for til in ('linear', 'optimal'):
        J.append(('a_%s_%s' % (fmt, til[:3]), 'tex=1 texfmt=%s textiling=%s texw=16 texh=16 pattern=grad check=tex size=16 pos=2' % (fmt, til),
                  TEXF(16, 16), 'all pixels texel(x,y); (8,8)=0x%08x (0,0)=0x%08x' % (rd(grad(8, 8)), rd(grad(0, 0)))))
for fmt in ('bgra8', 'rgba16f'):
    for n in (8, 16, 32):
        J.append(('b_%s_%d' % (fmt, n), 'tex=1 texfmt=%s texw=%d texh=%d pattern=grad check=tex size=%d pos=2%s' % (fmt, n, n, n, ' tol=1' if fmt == 'rgba16f' else ''),
                  TEXF(n, n), 'all pixels texel(x,y) as R,G,B,A; (%d,%d)=0x%08x%s' % (n // 2, n // 2, grad(n // 2, n // 2), ' (+-1)' if fmt == 'rgba16f' else '')))
for w, h in ((32, 32), (64, 48), (780, 1740)):
    for lo in ('clr', 'ld'):
        J.append(('c_%s_%dx%d' % (lo, w, h), 'width=%d height=%d pos=2 colour=0xff3060a0%s' % (w, h, ' ldmask=1' if lo == 'ld' else ''),
                  FV, 'every pixel 0xff3060a0'))
S = 0x80306090  # source with A 0x80
J.append(('d_b3_first', 'size=32 pos=0 colour=0x%08x blend=3 tol=1' % S, FV, 'inside 0x%08x outside 0x%08x' % (blend8(S, CLR, 3), CLR)))
J.append(('d_b1_first', 'size=32 pos=0 colour=0x%08x blend=1 tol=1' % S, FV, 'inside 0x%08x outside 0x%08x' % (blend8(S, CLR, 1), CLR)))
J.append(('d_b3_second', 'size=32 pos=2 draws=2 pos2=0 colour=0xff102030 colour2=0x%08x blend=3 tol=1' % S, FV,
          'inside draw 2 0x%08x, rest 0xff102030' % blend8(S, 0xff102030, 3)))
RB = 'fmt0=r32f size=32 pos=0 fcol=0.25,0.5,0.75,1'
J.append(('e_r32f_m15', RB + ' expect=0x%08x' % fb(0.25), FF, 'inside 0x%08x (0.25) outside 0' % fb(0.25)))
J.append(('e_r32f_m1', RB + ' wmask=1 expect=0x%08x' % fb(0.25), FF, 'inside 0x%08x outside 0' % fb(0.25)))
J.append(('e_r32f_m1add', RB + ' wmask=1 blend=2 expect=0x%08x' % fb(0.25), FF, 'inside 0x%08x (0+0.25) outside 0' % fb(0.25)))
J.append(('e_r32f_m1add2', 'fmt0=r32f size=32 pos=2 draws=2 pos2=0 fcol=0.25,0,0,1 fcol2=0.5,0,0,1 wmask=1 blend=2 expect1=0x%08x expect=0x%08x' % (fb(0.25), fb(0.75)),
          FF, 'draw-2 pixels 0x%08x (0.75), rest 0x%08x (0.25)' % (fb(0.75), fb(0.25))))
for m in (7, 4, 5):
    J.append(('f_bgra8_b%d' % m, 'format=bgra8 size=32 pos=0 colour=0x%08x blend=%d tol=1' % (S, m), FV,
              'memory inside 0x%08x outside 0x%08x' % (swaprb(blend8(S, CLR, m)), swaprb(CLR))))
for a in (0.5, 0.25):
    src, dst = (0.5 * a, 0.25 * a, 0.75 * a, a), (0.2, 0.4, 0.6, 1.0)
    r = [hb(src[i] + hb_f * (1 - a)) for i, hb_f in enumerate(struct.unpack('<4e', struct.pack('<4e', *dst)))]
    J.append(('g_f16_pm%d' % int(a * 100), 'fmt0=rgba16f natt=1 half=1 tol=1 size=32 pos=0 blend=3 fclr=0.2,0.4,0.6,1 fcol=%g,%g,%g,%g' % src, FV,
              'inside halves %s outside %s' % (' '.join('%04x' % v for v in r), ' '.join('%04x' % hb(v) for v in dst))))


def main():
    if len(sys.argv) != 2: print(__doc__); return 1
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    bad = 0
    for n, args, fr, p in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', fr, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            q = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
            if q.returncode: bad += 1; print('COMPILE FAIL', n, fn, q.stderr.strip())
    with open(os.path.join(out, 'jobs.txt'), 'w') as j, open(os.path.join(out, 'pred.txt'), 'w') as pl:
        j.write('# capst: draw/pass state refused by smelt-cmd mtlstate.rs + first-milestone needs (pvr/sh/gencapst.py)\n')
        for n, args, fr, p in J:
            j.write('%s va %s dir=tex/%s\n' % (n, args, n)); pl.write('%s RESULT PASS; %s\n' % (n, p))
    h = hashlib.sha256(open(os.path.join(out, 'pred.txt'), 'rb').read()).hexdigest()
    open(os.path.join(out, 'pred.sha256'), 'w').write('%s  pred.txt\n' % h)
    print('%d runs, %d compile failures, pred sha256 %s' % (len(J), bad, h)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
