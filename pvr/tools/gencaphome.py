#!/usr/bin/env python3
"""gencaphome.py: prepare a captrim2v capture batch (NOT run) of home pipelines that each differ from
fixed_vert_lph_spc + fixed_frag_lph_cph (vcomp m2v_fixed) in one respect. SPIR-V (iOS data) is copied
from the scratchpad into <PVRSP>/caphome1/push/tex/<name>/, never into git.
usage: gencaphome.py PVRSP   (writes PVRSP/caphome1/{push,jobs.txt,README.txt})"""
import os, shutil, sys, hashlib
sp = sys.argv[1]; cap = os.path.join(sp, 'caphome1'); allout = os.path.join(sp, 'vcomp/all/out')
# (name, row in vcomp/all, why)
JOBS = [
 ('h_blurds', 9, 'downsample_blur_vert_lph + variable_blur_downsample_frag_lph: texture/sampler heavy (explicit-LOD samples, 2 attachments)'),
 ('h_luma', 15, 'std_vert1_lph + luma_boost_lph: smaller fragment push block (44..92), ImageFetch + sample, 3 attachments, no blend'),
 ('h_afford', 92, 'std_vert1_lph + home_affordance_base_lph: second fragment varying and 2 colour outputs, 3 BDA blocks (push to 100)'),
]
src = os.path.join(sp, 'vcomp2/push')  # captri with pad/texhv options (superset of vcomp's)
os.makedirs(os.path.join(cap, 'push/tex'), exist_ok=True)
for f in ('captri', 'vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy(os.path.join(src if os.path.isdir(src) else os.path.join(sp, 'vcomp/push'), f), os.path.join(cap, 'push', f))
jobs = ['# caphome1: home pipelines, each one change vs fixed_vert_lph_spc+fixed_frag_lph_cph (captrim2v interface, att=3, push ranges 0..44 / 44..108)']
for n, r, why in JOBS:
    d = os.path.join(cap, 'push/tex', n); os.makedirs(d, exist_ok=True)
    for s, o in (('VERTEX', 'tri.vert.spv'), ('FRAGMENT', 'tri.frag.spv')): shutil.copy(os.path.join(allout, 'p%03d.VK_SHADER_STAGE_%s_BIT.spv' % (r, s)), os.path.join(d, o))
    jobs.append('m2v_%s va att=3 pbin=0 dir=tex/%s' % (n, n))
open(os.path.join(cap, 'jobs.txt'), 'w').write('\n'.join(jobs) + '\n')
rd = ['caphome1 (prepared by pvr/tools/gencaphome.py, NOT run). 3 captrim2v m2v jobs, vendor compiler via Vulkan, va att=3 pbin=0 as vcomp.',
      'No frozen prediction (the scene data is the fixed pipeline\'s; other shaders read zeros): picture FAIL is expected and does not stop runcap; the USC/PDS dumps are the measurement.',
      'captri = vcomp2/push/captri (pad/texhv options unused). SPIR-V copied from vcomp/all/out (rows below); iOS data stays out of git.']
rd += ['  m2v_%s = vcomp/all row %d: %s' % (n, r, w) for n, r, w in JOBS]
rd += ['Not possible with this captrim2v: a push block above 108 bytes (rows 19/41 need ~124+), so (2) is the smaller/different block.',
 'Check: python3 pvr/sh/runcap.py $PVRSP/caphome1 --list   Expected run ~1 min (3 draws, ~3 s each + push/pull), phone lock 30.',
 'Run (coordinator only, one line, no script):',
 '  S=/Users/ecemnurerdem/idroid-build/PHONE-STOP; H=/Users/ecemnurerdem/idroid-build/phonelock.sh; export ANDROID_SERIAL=172.19.5.82:5555; PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17; \\',
 '  [ ! -e $S ] && $H take caphome1 30 && [ "$(adb shell \'ps -A | grep -c libikernel\' </dev/null | tr -d \'\\r\')" = 0 ] && \\',
 '  (cd /Users/ecemnurerdem/pixel10-powervr-driver && python3 pvr/sh/runcap.py $PVRSP/caphome1 --phone /data/local/tmp/smeltcaphome1 </dev/null); $H release caphome1',
 '  (battery check as capff2/go.sh; runcap stops on hang/reboot/device lost/iOS on.)']
open(os.path.join(cap, 'README.txt'), 'w').write('\n'.join(rd) + '\n')
print(cap)
