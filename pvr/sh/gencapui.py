#!/usr/bin/env python3
"""Capture package capui1: vendor draws shaped like iOS's own UI passes, for what Smelt refuses most (pvr/UICAP-NOTES.md, UI-PASSES-PLAN.md).
Vendor Vulkan through captri20. "log" mode where the pass's commands matter, "va" where the texture's memory does.

usage: gencapui.py OUTDIR     makes OUTDIR (must not exist, not inside git): push/, jobs.txt, pred.txt, pred.sha256, README.txt

What makes a vendor pass one of iOS's: metal2vulkan's runtime renders dynamically (vkCmdBeginRendering), clears to zero every colour Metal does
not load, and stores a memoryless colour nowhere without calling it transient. captri's older packages did none of the three: dyn=6 zclr=1 stmask=.
The six r_ jobs change one of the runtime's settings at a time, to say which of them moves colour 0 to tile word 2.

Order = the passes a job can free (census of 17,035 recorded passes), so a stop loses the least.
"""
import hashlib, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); PVR = os.path.dirname(HERE); sys.path.insert(0, os.path.join(PVR, 'tools')); sys.path.insert(0, HERE)
NDK = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865'); CC = NDK + '/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android33-clang'
import gencap10 as G
import uicap_read

K = 0xc3965a21                                      # the draw's colour, four different bytes
SRC = '#version 450\nlayout(set = 0, binding = 0) uniform sampler2D s;\nlayout(location = 0) out vec4 o;\nvoid main() { %s }\n'
FS = {'flat': G.FRAG_PC,
      'all': '#version 450\nlayout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\nlayout(location = 0) out vec4 a;\nlayout(location = 1) out vec4 b;\n'
             'layout(location = 2) out vec4 c;\nvoid main() { a = p.c; b = p.c; c = p.c; }\n',
      'tex': SRC % 'o = texture(s, gl_FragCoord.xy * (1.0 / 64.0));',
      # band b of the view's levels shows level b; whole numbers up to the last step, so no sample lies on a texel's edge
      'levels': SRC % ('ivec2 p = ivec2(gl_FragCoord.xy); int l = p.y * textureQueryLevels(s) / 64; ivec2 z = textureSize(s, l); '
                       'o = textureLod(s, (vec2(p * z / 64) + 0.5) / vec2(z), float(l));')}
J = []


def job(name, args, fs, mode='log'): J.append((name, mode, args, fs))
def nm(s): return '%dx%d' % s
def wh(s): return 'width=%d height=%d' % s


def levels(s, n, more='texnocomp=1 texhv=1', tag=''):
    name = 'm_%s_%d%s' % (nm(s), n, tag)
    job(name, 'tex=1 texfmt=bgra8 texw=%d texh=%d %s pattern=lvl check=lvl addr=2 pos=2 size=64 texdump=o/%s.tex %s' % (s[0], s[1], 'levels=%d' % n if n else '', name, more), 'levels', 'va')


DYN = 'dyn=6 zclr=1'
IOS = 'pos=0 colour=0x%08x %s' % (K, DYN)


def level_target(s, n, l):
    """The blur chain's pass: BGRA8 level l of n, cleared and stored, RGBA16F behind it."""
    job('g_%s_%dof%d' % (nm(s), l, n), 'natt=2 attfmts=rgba16f stmask=2 attwm=15,0 format=bgra8 %s tlevels=%d tlevel=%d %s' % (IOS, n, l, wh(s)), 'flat')


def half(s, load=True):
    job('h_%s_%s' % (nm(s), 'ld' if load else 'clr'), 'fmt0=rgba16f natt=2 attfmts=rgba16f stmask=2 attwm=15,0 half=1 pos=0 fcol=1.5,-0.25,0.5,1 %s tiling=linear host=1 %s %s' %
        (DYN, 'ldmask=1 preload=1 fpre=0.1,0.5,2.5,-1' if load else 'fclr=0.1,0.5,2.5,-1', wh(s)), 'flat')


def depth(s, tag, more=''):
    """The pass with depth and stencil: BGRA8 loaded, RG32F and BGRA8 behind it."""
    job('z_%s_%s' % (nm(s), tag), 'natt=3 attfmts=rg32f,bgra8 stmask=6 attwm=15,0,0 format=bgra8 ldmask=1 preload=1 tiling=linear host=1 %s %s %s' % (IOS, more, wh(s)), 'flat')


def ladder(k): job('r_dyn%d' % k, 'natt=3 attfmts=rgba16f,r32f format=bgra8 pos=0 colour=0x%08x size=32 dyn=%d' % (K, k), 'all')


def jobs():
    job('q_mips', 'mipq=1', 'flat', 'plain')
    for s, n in (((512, 224), 6), ((104, 32), 3), ((224, 336), 4), ((256, 256), 5), ((124, 128), 4)): levels(s, n)
    levels((512, 224), 6, 'texnocomp=1 texhv=1 baselv=1 viewlv=4', '_from1')
    levels((512, 224), 6, 'texnocomp=1 texhv=1 texexport=1', '_exp'); levels((512, 224), 6, 'textiling=linear', '_lin'); levels((512, 224), 0, 'ahbmip=1', '_ahb')
    for s, n, l in (((256, 112), 6, 1), ((128, 56), 6, 2), ((16, 7), 6, 5), ((52, 16), 3, 1), ((112, 168), 4, 1)): level_target(s, n, l)
    for s in ((390, 102), (92, 20), (280, 12), (832, 1792)): half(s)
    half((200, 440), False)
    depth((478, 243), 'col'); depth((478, 243), 'ds', 'ds8=1'); depth((478, 243), 'dsclr', 'ds8=1 dsclr=1'); depth((478, 243), 'sten', 'ds8=1 dsclr=1 sten=1 sref=1'); depth((74, 44), 'ds', 'ds8=1'); depth((698, 338), 'ds', 'ds8=1')
    job('z_32x32_all', 'natt=3 attfmts=rg32f,bgra8 format=bgra8 pos=0 colour=0x%08x size=32 dyn=6' % K, 'all')
    for s in ((129, 129), (23, 23)): job('s_rg8_' + nm(s), 'tex=1 check=samp addr=2 pos=2 size=64 texfmt=rg8 texw=%d texh=%d filter=nearest pattern=code textiling=linear texhost=1' % s, 'tex')
    for k in range(1, 7): ladder(k)


README = '''%(name)s (prepared 2026-12-22 by pvr/sh/gencapui.py, NOT run). %(n)d vendor Vulkan captures, for what Smelt refuses most of iOS's own UI passes.
Letters: q what images of several levels there are (no GPU work); m textures of several levels; g a level as colour 0; h RGBA16F colour 0;
z BGRA8 + RG32F + BGRA8 with depth and stencil; s RG8 textures in rows; r which setting moves colour 0 to tile word 2.
push/captri = pvr/captri20.c, NDK android33-clang -O2 -s -Wall -Wextra -Werror -lvulkan -lnativewindow -lm,
sha256 %(sha)s; .so files = pvr/fulllog_gfx.c, vadump_gfx.c as in %(so)s.
Every job checks its own picture: RESULT PASS or FAIL; q_mips ends with RESULT QUERY. RESULT SKIP: the driver or gralloc makes no such image (likely for m_*_lin and
m_*_ahb: that is an answer too). The m jobs also write their texture's memory to o/NAME.tex, read after the render.
New under the loggers: Vulkan 1.3 devices with up to 8 extensions, dynamic rendering, pipeline libraries, one AHardwareBuffer with levels. captri asks for no feature the device
does not report; without the feedback loop or the libraries the g, h, z and r jobs end as RESULT SKIP.
Tried on the Mac against another Vulkan driver, never on the phone. No submit of ours: all GPU work is the vendor driver's.
Expected: 3 to 4 minutes over Wi-Fi (capshare2 took 5 s a job; at capshare1's 11 s it would be 6 to 7). One job is large (h_832x1792_ld).
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
runcap stops on a hang (30 s a job), signal, reboot, device lost and iOS on. A FAIL picture does not stop it: the words are the measurement.
After a stop, "--from NAME" goes on after the job that stopped; do that only after the user's yes.
Read the result (from a checkout that has pvr/tools/uicap_read.py: branch capui, or main once it is merged):
  python3 pvr/tools/uicap_read.py $PVRSP/%(name)s $PVRSP/capst
(capst: the RG8 texture already captured); for what depth and stencil change, the same with $PVRSP/%(name)s --pair z_478x243_col z_478x243_ds;
for every word of the h passes against smelt-cmd, sh pvr/tools/capshare-read/read.sh $PVRSP/%(name)s h_390x102_ld h_92x20_ld h_280x12_ld h_832x1792_ld h_200x440_clr
'''
CMD = ('S=/Users/ecemnurerdem/idroid-build/PHONE-STOP; H=/Users/ecemnurerdem/idroid-build/phonelock.sh; export ANDROID_SERIAL=${ANDROID_SERIAL:-172.19.5.82:5555}; '
       'PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17; \\\n  [ ! -e $S ] && (cd $PVRSP/NAME && shasum -a 256 -c pred.sha256) && $H take NAME 30 && '
       '{ [ "$(adb shell \'ps -A | grep -c libikernel\' </dev/null | tr -d \'\\r\')" = 0 ] && \\\n  (cd /Users/ecemnurerdem/pixel10-powervr-driver && python3 pvr/sh/runcap.py $PVRSP/NAME '
       '--phone /data/local/tmp/smeltNAME </dev/null); $H release NAME; }')


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith('-'): print(__doc__); return 2
    jobs(); out = os.path.abspath(sys.argv[1]); name = os.path.basename(out); so = 'capfmt81/push'
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    if not subprocess.run(['git', '-C', os.path.dirname(out), 'rev-parse', '--git-dir'], capture_output=True).returncode: print('refused: inside a git repository'); return 1
    push = os.path.join(out, 'push'); os.makedirs(push)
    subprocess.run([CC, '-O2', '-s', '-Wall', '-Wextra', '-Werror', os.path.join(PVR, 'captri20.c'), '-o', push + '/captri', '-lvulkan', '-lnativewindow', '-lm'], check=True)
    for f in ('fulllog_gfx.so', 'vadump_gfx.so'): shutil.copy(os.path.join(os.environ['PVRSP'], so, f), push)
    for fs, text in FS.items():
        d = os.path.join(push, 'tex', fs); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', text, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], check=True)
    with open(out + '/jobs.txt', 'w') as j, open(out + '/pred.txt', 'w') as p:
        j.write('# %s: passes shaped like iOS\'s own UI passes (pvr/sh/gencapui.py)\n' % name)
        p.write('Every job: RESULT PASS, but q_mips (QUERY) and, if there is no such image, m_*_exp, m_*_lin, m_*_ahb (SKIP).\n'
                'The words below: pvr/tools/uicap_read.py --predict. "entry" is the texture\'s image entry (word 2 and the low byte of word 3 are its address), "state" colour 0\'s.\n'
                'Tile words are those of the stored attachments. A VkRenderPass has 0 2 1 for the r jobs\' formats (29 older captures); that r_dyn1 already differs is the guess.\n'
                'Levels: every offset below is a hint from open source (Mesa), not from a capture.\n')
        for n, mode, a, fs in J:
            line = '%s %s %s dir=tex/%s' % (n, mode, a, fs); j.write(line + '\n'); p.write('%-22s %s\n' % (n, uicap_read.text(uicap_read.predict(uicap_read.Job(line, out)))))
    sha = lambda f: hashlib.sha256(open(f, 'rb').read()).hexdigest()
    open(out + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(out + '/pred.txt'))
    open(out + '/README.txt', 'w').write(README % dict(n=len(J), sha=sha(push + '/captri'), so=so, name=name, cmd=CMD.replace('NAME', name)))
    print('%d jobs in %s' % (len(J), out)); return 0


if __name__ == '__main__':
    sys.exit(main())
