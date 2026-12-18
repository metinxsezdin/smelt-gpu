#!/usr/bin/env python3
"""Capture batch capmix2 (prepared 2026-12-18, NOT run; $PVRSP/capmix was taken by the 2026-12-17 batch). Two folders:
OUT (graphics, push/captri = pvr/captri19.c + attbl=/attwm=/half readatt) and OUT+'c' (compute, push/captri = pvr/capcompg.c).
Each job varies one thing against its group's base, >= 3 values per field.
  a  3-target pass like the home screen (vcomp/spv/fixed3.meta.txt): c0 BGRA8 opaque, c1 RGBA16F premul over (One, 1-SA),
     c2 R32F additive (One, One) mask R (attbl=0,3,2 attwm=15,15,1). a_c1_*: 3 source colours, c1 read back (half=1
     readatt=1); a_c2_*: 3 value pairs over a first opaque draw, c2 read back (readatt=2)
  b  erase (Zero, 1-SA) on BGRA8 at source alpha 0x40, 0x80, 0xc0
  c  optimal BGRA8 texture 16x16, 32x32, 64x64 (grad, check=tex); the .va.ta3d holds the 0xec00000000 table pages
  s  10-bit c0 (A2R10G10B10 / A2B10G10R10) in the 3-target pass (store code of a 10-bit c0)
  l  log mode (command capture): c0 A2R10G10B10, A2B10G10R10, BGRA8, RGBA8 (3D +0xf8 format bit); c0 LOAD vs CLEAR
     single attachment at 32x32 and 64x48 (3D +0x4c/+0x50 bit 6)
  h  c0 LOAD in the home 3-target layout (c2 not stored), 32x32 and 64x48 va + log, 128x96 va
  d  (compute folder) own kernel, group size 16/64/128 at 7 groups, groups 3/7/64 at size 64 (CDM word 6, max_instances)
usage: gencapmix.py OUT   (OUT and OUTc must not exist; compiles SPIR-V with the NDK glslc and the two tools with NDK clang)
"""
import hashlib, os, shutil, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G
import gencapst as S
import gencapfmt as F
NDK = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android33-clang')
PVR = os.path.dirname(HERE)
SO = '/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/capfmt/push'  # vadump_gfx.so, fulllog_gfx.so (as used by capfmt)

def fb(x): return struct.unpack('<I', struct.pack('<f', x))[0]
def hq(x): return struct.unpack('<e', struct.pack('<e', x))[0]
def hb(x): return struct.unpack('<H', struct.pack('<e', x))[0]

F3 = G.frag([(0, 'vec4'), (1, 'vec4'), (2, 'float')], 'o = p.c; o1 = p.c; o2 = p.c.r;')
B3 = 'natt=3 attfmts=rgba16f,r32f attbl=0,3,2 attwm=15,15,1'
J = []  # (name, mode, args, frag, prediction)
CL1 = [hq(v) for v in (0, 0, 0x40 / 255, 1)]  # c1 clear as stored
for i, src in enumerate(((0.3, 0.15, 0.45, 0.5), (0.1, 0.2, 0.05, 0.25), (0.6, 0.5, 0.7, 0.75))):
    r = [hb(src[k] + CL1[k] * (1 - src[3])) for k in range(4)]
    J.append(('a_c1_pm%d' % i, 'va', 'format=bgra8 %s half=1 readatt=1 tol=1 size=32 pos=0 fcol=%s' % (B3, F.q(src)), F3,
              'RESULT PASS; c1 inside halves %s outside %s (+-1)' % (' '.join('%04x' % v for v in r), ' '.join('%04x' % hb(v) for v in CL1))))
for i, (a, b) in enumerate(((0.25, 0.5), (0.125, 0.375), (0.75, 0.0625))):
    J.append(('a_c2_add%d' % i, 'va', 'format=bgra8 %s readatt=2 size=32 pos=2 draws=2 pos2=0 fcol=%g,0,0,1 fcol2=%g,0,0,1 expect1=0x%08x expect=0x%08x' % (
        B3, a, b, fb(a), fb(a + b)), F3, 'RESULT PASS; c2 draw-2 pixels 0x%08x (%g), rest 0x%08x (%g)' % (fb(a + b), a + b, fb(a), a)))
for al in (0x40, 0x80, 0xc0):
    s = (al << 24) | 0x306090
    J.append(('b_erase_%02x' % al, 'va', 'format=bgra8 size=32 pos=0 colour=0x%08x blend=7 tol=1' % s, S.FV,
              'RESULT PASS; memory inside 0x%08x outside 0x%08x (+-1)' % (S.swaprb(S.blend8(s, S.CLR, 7)), S.swaprb(S.CLR))))
for n in (16, 32, 64):
    J.append(('c_tex_%d' % n, 'va', 'tex=1 texfmt=bgra8 texw=%d texh=%d pattern=grad check=tex size=%d pos=2' % (n, n, n), S.TEXF(n, n),
              'RESULT PASS; all pixels texel(x,y); (%d,%d)=0x%08x; .va.ta3d has 0xec00000000 pages' % (n // 2, n // 2, S.grad(n // 2, n // 2))))
FMT10 = {}
for f in ('a2r10', 'a2b10'):
    c, d1, d2 = F.C1, (0.25, 0.75, 0.3, 0.3), (0.9, 0.1, 0.6, 0.7)
    FMT10[f] = 'fmt0=%s fmtchk=1 size=32 tol=1 draws=2 pos=1 pos2=3 fclr=%s fcol=%s fcol2=%s expclr=0x%08x expect1=0x%08x expect=0x%08x' % (
        f, F.q(c), F.q(d1), F.q(d2), F.pack(f, c), F.pack(f, d1), F.pack(f, d2))
    FMT10[f + 'p'] = 'clear 0x%08x, top-left 0x%08x, right half 0x%08x (or RESULT SKIP)' % (F.pack(f, c), F.pack(f, d1), F.pack(f, d2))
    J.append(('s_%s_3t' % f, 'va', FMT10[f] + ' ' + B3, F3, 'RESULT PASS; c0 ' + FMT10[f + 'p']))
for f in ('a2r10', 'a2b10'):
    J.append(('l_fmt_%s' % f, 'log', FMT10[f], F.FV, 'RESULT PASS; c0 ' + FMT10[f + 'p']))
J.append(('l_fmt_bgra8', 'log', 'format=bgra8 size=32 pos=0 colour=0xff3060a0', S.FV, 'RESULT PASS; memory inside 0xffa06030'))
J.append(('l_fmt_rgba8', 'log', 'size=32 pos=0 colour=0xff3060a0', S.FV, 'RESULT PASS; memory inside 0xff3060a0'))
for w, h in ((32, 32), (64, 48)):
    for lo in ('clr', 'ld'):
        J.append(('l_%s_%dx%d' % (lo, w, h), 'log', 'width=%d height=%d pos=2 colour=0xff3060a0%s' % (w, h, ' ldmask=1' if lo == 'ld' else ''), S.FV,
                  'RESULT PASS; every pixel 0xff3060a0'))
for w, h, ms in ((32, 32, ('va', 'log')), (64, 48, ('va', 'log')), (128, 96, ('va',))):
    for m in ms:  # home 3-target layout: c0 BGRA8 LOAD + store, c1 RGBA16F, c2 R32F storeOp DONT_CARE
        J.append(('h_ld3_%dx%d_%s' % (w, h, m), m, 'format=bgra8 natt=3 attfmts=rgba16f,r32f ldmask=1 stmask=4 width=%d height=%d pos=2 colour=0xff3060a0' % (w, h), F3,
                  'RESULT PASS; c0 every pixel memory 0xffa06030'))
CJ = [('d_gs%d_x%d' % (gs, gx), gs, gx) for gs, gx in ((16, 7), (64, 7), (128, 7), (64, 3), (64, 64))]
COMP = '#version 450\nlayout(local_size_x = %d) in;\nlayout(set = 0, binding = 0) buffer B { uint w[]; } b;\nvoid main() { uint i = gl_GlobalInvocationID.x; b.w[i] = 3u * i + 1u; }\n'


def glslc(path, st):
    r = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, path, '-o', path + '.spv'], capture_output=True, text=True)
    if r.returncode: print('COMPILE FAIL', path, r.stderr.strip())
    return r.returncode != 0


def tool(src, out):
    r = subprocess.run([NDK, '-O2', '-s', '-Wall', '-Wextra', '-Werror', os.path.join(PVR, src), '-o', out, '-lvulkan', '-lm'], capture_output=True, text=True)
    if r.returncode: print('BUILD FAIL', src, r.stderr.strip())
    return r.returncode != 0


def finish(out, lines, preds, title):
    for x in ('vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy(os.path.join(SO, x), os.path.join(out, 'push', x))
    open(os.path.join(out, 'jobs.txt'), 'w').write('# %s (pvr/sh/gencapmix.py)\n' % title + ''.join(l + '\n' for l in lines))
    open(os.path.join(out, 'pred.txt'), 'w').write(''.join(p + '\n' for p in preds))
    h = hashlib.sha256(open(os.path.join(out, 'pred.txt'), 'rb').read()).hexdigest()
    open(os.path.join(out, 'pred.sha256'), 'w').write('%s  pred.txt\n' % h); return h


def main():
    if len(sys.argv) != 2: print(__doc__); return 1
    out = os.path.abspath(sys.argv[1]); outc = out + 'c'
    for o in (out, outc):
        if os.path.exists(o): print('refused: %s exists' % o); return 1
    bad = 0
    for n, m, args, fr, p in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', fr, 'frag')):
            open(os.path.join(d, fn), 'w').write(src); bad += glslc(os.path.join(d, fn), st)
    bad += tool('captri19.c', os.path.join(out, 'push', 'captri'))
    h1 = finish(out, ['%s %s %s dir=tex/%s' % (n, m, a, n) for n, m, a, fr, p in J], ['%s %s' % (n, p) for n, m, a, fr, p in J], 'capmix2 graphics')
    for n, gs, gx in CJ:
        d = os.path.join(outc, 'push', 'tex', n); os.makedirs(d)
        open(os.path.join(d, 'tri.comp'), 'w').write(COMP % gs); bad += glslc(os.path.join(d, 'tri.comp'), 'comp')
        for x in ('tri.vert.spv', 'tri.frag.spv'): open(os.path.join(d, x), 'wb').close()  # runcap --list placeholders
    bad += tool('capcompg.c', os.path.join(outc, 'push', 'captri'))
    h2 = finish(outc, ['%s va gs=%d gx=%d dir=tex/%s' % (n, gs, gx, n) for n, gs, gx in CJ],
                ['%s RESULT PASS; words 0..%d = 3i+1 (last 0x%08x), rest unchanged' % (n, gs * gx - 1, 3 * (gs * gx - 1) + 1) for n, gs, gx in CJ], 'capmix2c compute')
    print('%d + %d runs, %d failures, pred sha256 %s / %s' % (len(J), len(CJ), bad, h1, h2)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
