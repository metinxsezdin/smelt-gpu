#!/usr/bin/env python3
"""gencapimg.py: prepare (NOT run) capimg1, attribute-less primitive_image pairs (vertex_id + BDA globals) via captrim2v, push ranges from each shader's push block
(read here from the SPIR-V: vpe/fpb/fpe options of captrim2v.c). SPIR-V (iOS data) is copied from <PVRSP>/vcomp/all/out
into <PVRSP>/capimg1/push/tex/<name>/, never into git. captri is built by the caller into <PVRSP>/capimg1/push/captri.
usage: gencapimg1.py PVRSP"""
import os, shutil, struct, sys
sp = sys.argv[1]; cap = os.path.join(sp, 'capimg1'); allout = os.path.join(sp, 'vcomp/all/out')
JOBS = [  # (name, row in vcomp/all, why)
 ('i_frag', 268, 'primitive_image_vertex + primitive_image_fragment (lib 88b0364a, _shader_state uint4 = zeros, c0 BGRA8 One/1-SrcAlpha): vertex_id only, no vertex fetch, one BDA push pointer (8 B) vertex; 3 pointers + uint fragment push'),
 ('i_depth', 269, 'primitive_image_vertex + primitive_image_fragment_depth (same state, no depth attachment)'),
]

def pushblock(p):
    """(first member offset, end) of the PushConstant block, or None; end rounded up to 4."""
    w = struct.unpack('<%dI' % (os.path.getsize(p) // 4), open(p, 'rb').read()); i = 5; off = {}; ty = {}; var = None
    while i < len(w):
        op, n = w[i] & 0xffff, w[i] >> 16; a = w[i + 1:i + n]; i += n
        if op == 72 and a[2] == 35: off[(a[0], a[1])] = a[3]            # OpMemberDecorate Offset
        elif op == 59 and a[2] == 9: var = a[0]                           # OpVariable PushConstant -> pointer type
        elif op in (21, 22, 23, 24, 28, 30, 32, 39): ty[a[0]] = (op, a[1:])
    if var is None: return None
    def size(t):
        op, a = ty[t]
        if op in (21, 22): return a[0] // 8
        if op in (23, 24): return a[1] * size(a[0])
        if op in (32, 39): return 8
        if op == 30: return max(off[(t, k)] + size(m) for k, m in enumerate(a))
        raise SystemExit('push block type %d not handled in %s' % (op, p))
    st = ty[var][1][1]; e = size(st)
    return min(off[(st, k)] for k in range(len(ty[st][1]))), (e + 3) & ~3

os.makedirs(os.path.join(cap, 'push/tex'), exist_ok=True)
for f in ('vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy(os.path.join(sp, 'vcomp2/push', f), os.path.join(cap, 'push', f))
if os.path.exists(os.path.join(sp, 'caphome2/push/captri')): shutil.copy(os.path.join(sp, 'caphome2/push/captri'), os.path.join(cap, 'push/captri'))
jobs = ['# capimg1: home pipelines with the push ranges from their own push blocks (captrim2v vpe/fpb/fpe), att=3']; rd = []
for n, r, why in JOBS:
    d = os.path.join(cap, 'push/tex', n); os.makedirs(d, exist_ok=True); pb = {}
    for s, o in (('VERTEX', 'tri.vert.spv'), ('FRAGMENT', 'tri.frag.spv')):
        src = os.path.join(allout, 'p%03d.VK_SHADER_STAGE_%s_BIT.spv' % (r, s)); shutil.copy(src, os.path.join(d, o)); pb[s] = pushblock(src)
    v = pb['VERTEX'] or (0, 4); f = pb['FRAGMENT'] or (v[1], v[1] + 4)
    opt = 'vpe=%d fpb=%d fpe=%d' % (v[1], f[0] & ~3, f[1])
    jobs.append('m2v_%s va att=3 pbin=0 %s dir=tex/%s' % (n, opt, n))
    rd.append('  m2v_%s = vcomp/all row %d (%s): %s' % (n, r, opt, why))
open(os.path.join(cap, 'jobs.txt'), 'w').write('\n'.join(jobs) + '\n')
hd = ['capimg1 (prepared by pvr/tools/gencapimg1.py, NOT run). %d captrim2v m2v jobs, vendor compiler via Vulkan, va att=3 pbin=0.' % len(JOBS),
      'captri = pvr/captrim2v.c with vpe/fpb/fpe (push ranges from the SPIR-V push block; defaults 44/44/108 keep old jobs identical).',
      'Attribute-less: captrim2v still binds its 48-byte vertex buffer, unused by the shader (extra attributes are legal); BDA/descriptors are captrim2v test data, so the picture is meaningless. No frozen prediction: picture FAIL is expected and does not stop runcap; the USC/PDS dumps are the measurement. iOS SPIR-V stays out of git.']
tl = ['Check: python3 pvr/sh/runcap.py $PVRSP/capimg1 --list   Expected run ~1 min (%d draws), phone lock 30.' % len(JOBS),
 'Run (coordinator only, one line, no script):',
 '  S=/Users/ecemnurerdem/idroid-build/PHONE-STOP; H=/Users/ecemnurerdem/idroid-build/phonelock.sh; export ANDROID_SERIAL=172.19.5.82:5555; PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17; \\',
 '  [ ! -e $S ] && $H take capimg1 30 && [ "$(adb shell \'ps -A | grep -c libikernel\' </dev/null | tr -d \'\\r\')" = 0 ] && \\',
 '  (cd /Users/ecemnurerdem/pixel10-powervr-driver && python3 pvr/sh/runcap.py $PVRSP/capimg1 --phone /data/local/tmp/smeltcapimg1 </dev/null); $H release capimg1',
 '  (battery check as capff2/go.sh; runcap stops on hang/reboot/device lost/iOS on.)']
open(os.path.join(cap, 'README.txt'), 'w').write('\n'.join(hd + rd + tl) + '\n')
print(cap)
