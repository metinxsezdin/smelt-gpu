#!/usr/bin/env python3
"""Capture batch capshare: pictures in rows as targets and as sources (EXTERNAL-MEMORY.md, the cells marked [C]).
Vendor Vulkan through captri19 (its capshare options), fulllog "log" mode: commands and buffers of every job.

usage: gencapshare.py BATCH OUTDIR    makes OUTDIR (must not exist, not inside git): push/, jobs.txt, pred.txt, README.txt
       gencapshare.py BATCH --cells   prints which cell each job is for
BATCH 1: capshare1 (run 2026-12-22, 44 of 44 pictures right). BATCH 2: the sizes its reader still missed, all small.

What decides the jobs:
  - Plain LINEAR images always have rows of exactly their width, and none of our formats may be filtered there (memq1). So every longer
    row and every filtered source is an AHardwareBuffer with CPU use. Its row length is gralloc's choice (128 bytes per step for the
    one width measured): captri prints it, and wantpad= makes the job FAIL when it is not the kind the job needs.
  - A source job draws one full-screen triangle into a 64x64 target and samples at (x + 1/2) / 64. For 780x1740, 300x300 and 100x36 no
    nearest sample lies on a texel's edge and every filter weight is a multiple of 1/32.
  - Nearest reads "code" texels (each names its x and y), or "hash" where the target cannot hold the code exactly (tol 1);
    filtering reads "hash", whose neighbours differ strongly.
  - Captures on disk count: 3 attachments with LOAD in plain rows are in cap21 at 32x32, 100x36 and 1080x2410, an RGBA16F target in rows
    is in cap30 at 32x32; so only 780x1740 (and 104x32) are asked here. The reader takes those packages too.
"""
import hashlib, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); PVR = os.path.dirname(HERE); sys.path.insert(0, os.path.join(PVR, 'tools'))
NDK = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865'); CC = NDK + '/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android33-clang'
from gencapfmt81 import word as srgb_word, q  # memory word of a linear colour in a BGRA8 sRGB target
import gencap10 as G

K = 0xc3965a21                                      # the draw's colour, four different bytes
SRC = '#version 450\nlayout(set = 0, binding = 0) uniform sampler2D s;\nlayout(location = 0) out vec4 o;\nvoid main() { %s }\n'
UV = 'gl_FragCoord.xy * (1.0 / 64.0)'
FS = {'flat': G.FRAG_PC, 'tex': SRC % ('o = texture(s, %s);' % UV),
      'index': SRC % ('uint i = uint(texture(s, %s).r + 0.5); o = vec4(i & 255u, i >> 8 & 255u, i >> 16 & 255u, 255u) / 255.0;' % UV)}
J = []


def job(cell, name, args, fs='flat'): J.append((cell, name, args, fs))


def nm(s): return '%dx%d' % s
def wh(s): return 'width=%d height=%d' % s


def target(s, ahb=None, fmt='bgra8'):
    """Colour 0 cleared, the centred triangle drawn. ahb: None = plain linear, 0/1 = AHardwareBuffer with that wantpad."""
    job(fmt.upper() + ' target' + (', AHardwareBuffer' if ahb is not None else ''), '%s_%s_%s' % ('at' if ahb is not None else 't', fmt, nm(s)),
        '%s format=%s colour=0x%08x %s' % (where(ahb), fmt, K, wh(s)))


def where(ahb): return 'tiling=linear' if ahb is None else 'ahb=1 wantpad=%d' % ahb


def half(s, ahb=None):
    job('RGBA16F target' + (', AHardwareBuffer' if ahb is not None else ''), ('at' if ahb is not None else 't') + '_rgba16f_' + nm(s),
        'fmt0=rgba16f natt=1 half=1 pos=0 fclr=0.1,0.5,2.5,-1 fcol=1.5,-0.25,0.5,1 %s %s' % (where(ahb), wh(s)))


def srgb(s, ahb=None):
    clr, col = (0.1, 0.6, 0.9, 1.0), (0.25, 0.75, 0.35, 0.4)
    job('sRGB target' + (', AHardwareBuffer' if ahb is not None else ''), ('at' if ahb is not None else 't') + '_srgb_' + nm(s),
        'fmt0=bgra8srgb tol=1 pos=0 fclr=%s fcol=%s expclr=0x%08x expect=0x%08x %s %s' % (q(clr), q(col), srgb_word(clr), srgb_word(col), where(ahb), wh(s)))


def three(load, ahb, s=(780, 1740)):
    """iOS's pass: c0 BGRA8 in rows, c1 RGBA16F and c2 R32F memoryless and cleared; the draw writes c0 only."""
    keep = 'ldmask=1 preload=1' + ('' if ahb is not None else ' host=1') if load else 'ldmask=0'
    job('3 attachments, c0 %s%s' % ('LOAD' if load else 'CLEAR', ', AHardwareBuffer' if ahb is not None else ''),
        '%s3_%s_%s' % ('ap' if ahb is not None else 'p', 'ld' if load else 'clr', nm(s)),
        'natt=3 attfmts=rgba16f,r32f trmask=6 attwm=15,0,0 format=bgra8 pos=0 colour=0x%08x %s %s %s' % (K, keep, where(ahb), wh(s)))


def source(fmt, s, filt='nearest', ahb=None):
    exact = fmt in ('rgba8', 'bgra8', 'r32f')
    pat = 'pattern=code' if exact and filt == 'nearest' else 'pattern=hash tol=%d' % (1 if filt == 'nearest' else 2)
    mem = 'textiling=linear texhost=1' if ahb is None else 'texahb=1 wantpad=%d' % ahb
    job('%s source%s' % ({'bgra8srgb': 'sRGB'}.get(fmt, fmt.upper()), '' if ahb is None else ', rows longer than the width' if ahb else ', AHardwareBuffer, rows = width'),
        '%s_%s_%s_%s' % ('s' if ahb is None else 'as', fmt.replace('bgra8srgb', 'srgb'), nm(s), 'near' if filt == 'nearest' else 'lin'),
        'tex=1 check=samp addr=2 pos=2 size=64 texfmt=%s texw=%d texh=%d filter=%s %s %s' % (fmt, s[0], s[1], filt, pat, mem), 'index' if fmt == 'r32f' else 'tex')


S, M, L, E, T = (100, 36), (300, 300), (780, 1740), (64, 64), (96, 48)


def batch1():
    # Small and plain first, the first AHardwareBuffer second, the large ones last: a stop loses as little as possible.
    target(E); target(E, 0); target(S, 1)
    source('bgra8', T); source('bgra8', T, ahb=0)
    source('bgra8', S, ahb=1); source('bgra8', S, 'linear', 1); source('rgba8', S, ahb=1); source('rgba8', S, 'linear', 1)
    source('rgba16f', S); source('rgba16f', S, ahb=1); source('r32f', S); source('bgra8srgb', S)
    half((104, 32)); srgb(E); three(False, None, E); three(False, 0, E); three(False, None, S); target(M, 1)
    source('bgra8', M, ahb=1); source('rgba8', M, ahb=1); source('rgba16f', M); source('rgba16f', M, ahb=1); source('r32f', M); source('bgra8srgb', M)
    srgb((512, 224))
    target(L); target(L, 1); three(False, None); three(True, None); three(False, 1); three(True, 1)
    source('bgra8', L, ahb=1); source('bgra8', L, 'linear', 1); source('rgba8', L, ahb=1)
    half(L); half(L, 1); source('rgba16f', L); source('rgba16f', L, ahb=1); source('rgba16f', L, 'linear', 1)
    source('r32f', L); source('bgra8srgb', L); srgb(L); source('bgra8srgb', L, 'linear', 1)


def batch2():
    """What capshare1 left with fewer than 3 sizes, and RGBA8 targets in longer rows, which it did not have at all."""
    target(S); source('bgra8', S); source('bgra8', M)
    for s in (S, (200, 120), M): target(s, 1, 'rgba8')
    for s in (S, M): half(s, 1); three(False, 1, s); three(True, 1, s)


README = '''%(name)s (prepared 2026-12-22 by pvr/sh/gencapshare.py, NOT run). %(n)d vendor Vulkan captures (log mode): pictures in rows as targets and
as sources, plain LINEAR memory and AHardwareBuffers. They are for the cells marked [C] in EXTERNAL-MEMORY.md; pred.txt names the cell of each job.
push/captri = pvr/captri19.c with its capshare options, NDK android33-clang -O2 -s -Wall -Wextra -Werror -lvulkan -lnativewindow -lm,
sha256 %(sha)s; .so files = pvr/fulllog_gfx.c, vadump_gfx.c as in %(so)s.
Every job checks its own picture: RESULT PASS or FAIL. FAIL also when an AHardwareBuffer's rows are not as the job needs them, or when the
buffer read by the CPU differs from the copy. RESULT SKIP: an extension is missing.
%(a)d jobs allocate an AHardwareBuffer (gralloc), import it into Vulkan and use it on the GPU, under the call logger.
%(before)s captri asks for 2 device
extensions there. The logger reads every mapping whose name has "dmabuf", so also the CPU's view of these buffers, if it is mapped then.
The logger's own calls and all plain jobs are as before. No submit of ours: all GPU work is the vendor driver's.
%(time)s
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
runcap stops on a hang (30 s a job), signal, reboot, device lost and iOS on. A FAIL picture does not stop it: the words are the measurement.
After a stop, "--from NAME" goes on after the job that stopped; do that only after the user's yes.
Read the result:  sh %(repo)s/pvr/tools/capshare-read/read.sh %(read)s
(all of them: the earlier captures give the cells their other sizes)
'''
CMD = ('S=/Users/ecemnurerdem/idroid-build/PHONE-STOP; H=/Users/ecemnurerdem/idroid-build/phonelock.sh; export ANDROID_SERIAL=${ANDROID_SERIAL:-172.19.5.82:5555}; '
       'PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17; \\\n  [ ! -e $S ] && (cd $PVRSP/NAME && shasum -a 256 -c pred.sha256) && $H take NAME 30 && '
       '{ [ "$(adb shell \'ps -A | grep -c libikernel\' </dev/null | tr -d \'\\r\')" = 0 ] && \\\n  (cd %s && python3 pvr/sh/runcap.py $PVRSP/NAME '
       '--phone /data/local/tmp/smeltNAME </dev/null); $H release NAME; }')


BATCH = {
    '1': (batch1, 'memq1 did the same allocations and imports without a draw and without the logger; shadow117 drew into such a buffer.',
          'Measured: 16 minutes over Wi-Fi (11 s a small job, 30 s and more a 780x1740 one).', ('cap21', 'cap30')),
    '2': (batch2, 'capshare1 did the same with 23 jobs, no stop.', 'Expected: 2 to 3 minutes over Wi-Fi (small jobs took 11 s each in capshare1).', ('capshare1', 'cap21', 'cap30')),
}


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in BATCH: print(__doc__); return 2
    make, before, time, others = BATCH[sys.argv.pop(1)]; make()
    if sys.argv[1:] == ['--cells']:
        for c, n, _, _ in J: print('%-26s %s' % (n, c))
        return 0
    if sys.argv[1].startswith('-'): print(__doc__); return 2
    out = os.path.abspath(sys.argv[1]); name = os.path.basename(out); so = 'capfmt81/push'
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    if not subprocess.run(['git', '-C', os.path.dirname(out), 'rev-parse', '--git-dir'], capture_output=True).returncode: print('refused: inside a git repository'); return 1
    push = os.path.join(out, 'push'); os.makedirs(push)
    subprocess.run([CC, '-O2', '-s', '-Wall', '-Wextra', '-Werror', os.path.join(PVR, 'captri19.c'), '-o', push + '/captri', '-lvulkan', '-lnativewindow', '-lm'], check=True)
    for f in ('fulllog_gfx.so', 'vadump_gfx.so'): shutil.copy(os.path.join(os.environ['PVRSP'], so, f), push)
    for fs, text in FS.items():
        d = os.path.join(push, 'tex', fs); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', text, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], check=True)
    with open(out + '/jobs.txt', 'w') as j, open(out + '/pred.txt', 'w') as p:
        j.write('# %s: pictures in rows, plain and AHardwareBuffer (pvr/sh/gencapshare.py)\n' % name)
        p.write('Every job: RESULT PASS. Words: as smelt-cmd of commit %s builds them; pvr/tools/capshare-read compares.\n'
                'AHardwareBuffer rows (a guess from memq1): the next multiple of 128 bytes.\n' %
                subprocess.run(['git', '-C', HERE, 'log', '-1', '--format=%h', '--', '../../smelt/smelt-cmd'], capture_output=True, text=True).stdout.strip())
        for c, n, a, fs in J:
            j.write('%s log %s dir=tex/%s\n' % (n, a, fs)); p.write('%-26s %s\n' % (n, c))
    sha = lambda f: hashlib.sha256(open(f, 'rb').read()).hexdigest()
    open(out + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(out + '/pred.txt'))
    repo = '/Users/ecemnurerdem/pixel10-powervr-driver'  # runcap.py is the same on main; the package needs nothing else from the repository
    open(out + '/README.txt', 'w').write(README % dict(n=len(J), a=sum('ahb=1' in x[2] for x in J), sha=sha(push + '/captri'), so=so, repo=os.path.dirname(PVR),
        name=name, before=before, time=time, read=' '.join('$PVRSP/' + x for x in (name,) + others), cmd=(CMD % repo).replace('NAME', name)))
    print('%d jobs in %s' % (len(J), out)); return 0


if __name__ == '__main__':
    sys.exit(main())
