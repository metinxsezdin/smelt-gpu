#!/usr/bin/env python3
"""Capture package capui2: the vendor's words for everything Smelt still refuses of iOS's UI passes (pvr/UICAP-NOTES.md, UI-PASSES-PLAN.md).
Vendor Vulkan through capcover.c, which makes a pass as metal2vulkan's runtime does. "log" mode where the pass's commands matter, "va" where the texture's memory does.

usage: gencapui2.py OUTDIR     makes OUTDIR (must not exist, not inside git): push/, jobs.txt, pred.txt, pred.sha256, README.txt

Order = the passes a job can free (all1 and all2, 262,491 passes on the phone, first reason only), so a stop loses the least.
"""
import hashlib, os, shutil, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); PVR = os.path.dirname(HERE); sys.path.insert(0, os.path.join(PVR, 'tools')); sys.path.insert(0, HERE)
import gencapui as one, uicover_read as rd
from gencap10 import GLSLC
CC, CMD = one.CC, one.CMD

VERT = '#version 460\nlayout(location = 0) in vec4 v;\nvoid main() { gl_Position = v; }\n'
P = 'layout(push_constant) uniform P { vec4 c; uint tex, smp, levels; float z; uint tw, th; } p;\nlayout(location = 0) out vec4 o;\n'
S = '#version 460\n#extension GL_EXT_nonuniform_qualifier : require\nlayout(set = 1, binding = 0) uniform texture2D t[];\nlayout(set = 1, binding = 2) uniform sampler s[];\n%s' + P
# Pixel q of 64 shows texel q * z / 64 of level l, at the texel's middle.
AT = 'ivec2 q = ivec2(gl_FragCoord.xy); int l = %s; ivec2 z = max(ivec2(p.tw, p.th) >> l, ivec2(1)); vec2 c = (vec2(q * z / 64) + 0.5) / vec2(z); '
T = 'textureLod(sampler2D(%s[p.tex], s[p.smp]), c, float(l))'
LEVEL = AT % 'q.y * int(p.levels) / 64'; BASE = AT % '0'
FS = {'flat': '#version 460\n' + P + 'void main() { o = p.c; }\n', 'fdepth': '#version 460\n' + P + 'void main() { o = p.c; gl_FragDepth = p.z; }\n',
      'tex': S % '' + 'void main() { %so = %s; }\n' % (BASE, T % 't'), 'mips': S % '' + 'void main() { %so = %s; }\n' % (LEVEL, T % 't'),
      'mips16': S % '' + 'void main() { %sivec3 n = ivec3(%s.xyz); o = vec4(n.x & 255, n.y & 255, (n.x >> 8 & 3) | (n.y >> 8 & 3) << 2 | n.z << 4, 255) / 255.0; }\n' % (LEVEL, T % 't'),
      'planes': S % 'layout(set = 2, binding = 0) uniform texture2D u[];\n' + 'void main() { %so = vec4(%s.r, %s.rg, 1); }\n' % (BASE, T % 't', T % 'u'),
      'plane0': S % '' + 'void main() { %so = vec4(%s.r, 0, 0, 1); }\n' % (BASE, T % 't')}
# Like iOS's: the vertex program loads constants and passes on more than the position (four words more).
VS = {'vary': '#version 460\nlayout(location = 0) in vec4 v;\nlayout(push_constant) uniform P { vec4 c; } p;\nlayout(location = 0) out vec4 c;\nvoid main() { c = p.c; gl_Position = v; }\n'}
FS['vary'] = '#version 460\nlayout(location = 0) in vec4 c;\nlayout(location = 0) out vec4 o;\nvoid main() { o = c; }\n'
J = []


def job(name, args, fs, mode='log'): J.append((name, mode, args, fs))
def nm(s): return '%dx%d' % s


def jobs():
    # How far the triangle limit may go: x_4000 has 12,000 corners, twice iOS's most.
    for n in (1000, 4000): job('x_%d' % n, 'scene=tris tris=%d w=780 h=1740 att=rgba16f,r32f load=1' % n, 'flat')
    # 542, then the levels: 6,919 and 6,669 passes.
    for i, s in ((5, (352, 352)), (300, (704, 352)), (40000, (352, 352))): job('p_%d_%s' % (i, nm(s)), 'tex=planes full=1 idx=%d tw=%d th=%d' % (i, *s), 'planes')
    for k in (1, 2): job('p_5_pad%d' % k, 'tex=planes full=1 idx=5 tw=352 th=352 pad=%d' % k, 'planes')
    job('p_5_unread', 'tex=planes full=1 idx=5 tw=352 th=352 read2=0', 'plane0'); job('p_5_two', 'tex=planes full=1 idx=5 tw=352 th=352 read2=0 sets=2', 'plane0')
    for s, n in (((32, 88), 4), ((28, 128), 4), ((32, 400), 4), ((20, 40), 4), ((100, 12), 3), ((448, 960), 5), ((448, 768), 5), ((384, 576), 5)): job('m_%s_%d' % (nm(s), n), 'tex=mips tw=%d th=%d levels=%d' % (*s, n), 'mips', 'va')
    for s, n in (((224, 112), 4), ((64, 48), 3), ((256, 256), 5)): job('m_%s_%d_16f' % (nm(s), n), 'tex=mips tfmt=rgba16f tw=%d th=%d levels=%d' % (*s, n), 'mips16', 'va')
    # Lines 4,014, then the depth passes 3,677.
    for n in (38, 63, 157): job('l_%d' % (2 * n), 'scene=lines seg=%d w=780 h=1740 att=rgba16f,r32f load=1' % n, 'flat')
    job('l_76_indexed', 'scene=ilines seg=38 w=780 h=1740 att=rgba16f,r32f load=1', 'flat'); job('l_76_alone', 'scene=lines seg=38', 'flat')
    for sc in ('ios', 'depth', 'stencil', 'masks'): job('d_' + sc, 'ds=d32s8 scene=%s' % sc, 'flat')
    job('d_frag', 'ds=d32s8 scene=frag', 'fdepth'); job('d_clr1', 'ds=d32s8 scene=depth dval=1 sval=1', 'flat'); job('d_clr2', 'ds=d32s8 scene=stencil dval=0.5 sval=90', 'flat'); job('d_clr3', 'ds=d32s8 scene=one dval=0.25 sval=255', 'flat')
    for s in ((780, 1740), (832, 1792), (200, 440)): job('d_' + nm(s), 'ds=d32s8 scene=ios w=%d h=%d att=rg32f,bgra8 load=1' % s, 'flat')
    # 554 1,166, 110 831, ASTC 816.
    for s in ((780, 1740), (195, 435), (116, 116)): job('t10_' + nm(s), 'tex=a2r10 tw=%d th=%d' % s, 'tex')
    for s in ((143, 143), (64, 48), (300, 200)): job('t16_' + nm(s), 'tex=rgba16 tw=%d th=%d' % s, 'tex')
    for s in ((780, 1740), (162, 162), (342, 162)): job('a_' + nm(s), 'tex=astc tw=%d th=%d' % s, 'tex', 'va')
    # What the hook does not hand over yet: 542, 554 and 550 as colour 0.
    for s, l in (((352, 352), 1), ((704, 352), 1), ((64, 64), 1), ((352, 352), 0)): job('f_%s_%s' % (nm(s), 'ld' if l else 'clr'), 'c0=rgba16f att=rg32f,bgra8 ds=d32s8 scene=ios w=%d h=%d load=%d' % (*s, l) + ('' if l else ' clr=0.5,-2,0,1'), 'flat')
    for s, l, a in (((780, 1740), 1, 'rgba16f,r32f'), ((780, 1740), 0, 'rgba16f,r32f'), ((195, 435), 1, 'rgba16f,r32f'), ((116, 116), 0, 'rgba16f'), ((64, 64), 1, 'rgba16f')):
        job('b_%s_%s%s' % (nm(s), 'ld' if l else 'clr', '' if ',' in a else '_2'), 'c0=a2r10 att=%s w=%d h=%d load=%d' % (a, *s, l) + ('' if l else ' clr=0,0.5,1,1'), 'flat')
    # The boot's passes with 2 and 4 samples, and the limit of 1000 triangles (960 passes in all2).
    for s in ((780, 1740), (390, 870), (64, 64)): job('s2_' + nm(s), 'c0=srgb ms=2 ds=d16 dval=1 rows=0 w=%d h=%d' % s, 'flat')
    for s in ((780, 1740), (390, 870), (64, 64)): job('s4_' + nm(s), 'ms=4 rows=0 w=%d h=%d' % s, 'flat')
    for n in (16000, 64000): job('x_%d' % n, 'scene=tris tris=%d w=780 h=1740 att=rgba16f,r32f load=1' % n, 'flat')


README = '''%(name)s (prepared 2026-12-23 by pvr/sh/gencapui2.py, NOT run). %(n)d vendor Vulkan captures, for everything Smelt still refuses of iOS's UI passes.
Letters: p two-plane textures (format 542); m levels with blocks under 8 texels, sides over 512, RGBA16F; l lines; d depth and stencil; t textures of 10 and 16 bits
a channel (554, 550, 110); a ASTC; f and b colour 0 as 542, 554 and 550 have it; s 2 and 4 samples; x more than 1000 triangles.
push/captri = pvr/capcover.c (a new program), NDK android33-clang -O2 -s -Wall -Wextra -Werror -lvulkan -lm,
sha256 %(sha)s; .so files = pvr/fulllog_gfx.c, vadump_gfx.c as in %(so)s.
Every job checks its own picture: RESULT PASS or FAIL. RESULT SKIP: the driver makes no such image or lacks a feature (that is an answer too).
New under the loggers: several samples, up to 36 draws with a depth and stencil state each, up to 65,000 triangles in one draw.
x_1000 and x_4000 are the first: they say how far the triangle limit may go. x_16000 and x_64000 are the last on purpose: they may fill the parameter memory, so
that the VENDOR's driver has to render in parts. That is what they are for.
Tried on the Mac against another Vulkan driver, never on the phone. No submit of ours: all GPU work is the vendor driver's.
Expected: 5 to 6 minutes over Wi-Fi at capshare2's 5 s a job, 11 at capshare1's.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (one line; iOS off; it does not move PHONE-STOP):
  %(cmd)s
runcap stops on a hang (30 s a job), signal, reboot, device lost and iOS on. A FAIL picture does not stop it: the words are the measurement.
After a stop, "--from NAME" goes on after the job that stopped; do that only after the user's yes.
Read the result (from a checkout that has pvr/tools/uicover_read.py):
  python3 pvr/tools/uicover_read.py $PVRSP/%(name)s          (-v for every measured word; --draws d_ios for the state items of each draw; --diff x_1000 x_64000)
'''


PRED = ('Every job: RESULT PASS; SKIP for t16_*, t10_* or b_* if there is no such image in rows, for s2_* if sRGB has no 2 samples.\n'
        'The words below: pvr/tools/uicover_read.py --predict. A key with ? is a guess; "nothing" is a question. "entry": the image entry (word 2 and the low byte of word 3 are its address).\n'
        'Levels: the rule of capui1 (7 images, blocks of 8 and more, sides up to 512) carried on. ASTC: cap6\'s format code (2 sizes); the order of the blocks was never seen.\n'
        'Depth: capui1\'s words at 3 other sizes. What a clear stencil value, the comparisons, operations, masks and references are in the state items is a question.\n')


def main(jobs=jobs, readme=README, pred=PRED):
    if len(sys.argv) != 2 or sys.argv[1].startswith('-'): print(__doc__); return 2
    jobs(); out = os.path.abspath(sys.argv[1]); name = os.path.basename(out); so = 'capfmt81/push'
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    if not subprocess.run(['git', '-C', os.path.dirname(out), 'rev-parse', '--git-dir'], capture_output=True).returncode: print('refused: inside a git repository'); return 1
    push = os.path.join(out, 'push'); os.makedirs(push)
    subprocess.run([CC, '-O2', '-s', '-Wall', '-Wextra', '-Werror', os.path.join(PVR, 'capcover.c'), '-o', push + '/captri', '-lvulkan', '-lm'], check=True)
    for f in ('fulllog_gfx.so', 'vadump_gfx.so'): shutil.copy(os.path.join(os.environ['PVRSP'], so, f), push)
    for fs, text in FS.items():
        d = os.path.join(push, 'tex', fs); os.makedirs(d)
        for fn, src, st in (('tri.vert', VS.get(fs, VERT), 'vert'), ('tri.frag', text, 'frag')):
            open(os.path.join(d, fn), 'w').write(src)
            subprocess.run([GLSLC, '--target-env=vulkan1.3', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], check=True)
    with open(out + '/jobs.txt', 'w') as j, open(out + '/pred.txt', 'w') as p:
        j.write('# %s (pvr/sh/%s)\n' % (name, os.path.basename(sys.argv[0])))
        p.write(pred)
        for n, mode, a, fs in J: line = '%s %s %s dir=tex/%s' % (n, mode, a, fs); j.write(line + '\n'); p.write('%-20s %s\n' % (n, rd.text(rd.predict(rd.Job(line, out)))))
    sha = lambda f: hashlib.sha256(open(f, 'rb').read()).hexdigest()
    open(out + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(out + '/pred.txt'))
    open(out + '/README.txt', 'w').write(readme % dict(n=len(J), sha=sha(push + '/captri'), so=so, name=name, cmd=CMD.replace('NAME', name)))
    print('%d jobs in %s' % (len(J), out)); return 0


if __name__ == '__main__':
    sys.exit(main())
