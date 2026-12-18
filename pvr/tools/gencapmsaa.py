#!/usr/bin/env python3
"""gencapmsaa.py: prepare (NOT run) capmsaa1, vendor captures of MSAA render passes. One draw, the m2v fixed pipeline
(fixed_vert_lph_spc + fixed_frag_lph_cph, captrim2v, as iOS home: atts=3 samples=2); each job differs from a neighbour
in one variable: samples 1/2/4/8, resolve of c0 to a 1-sample target, storeOp of c0 (st0), att 1/3.
SPIR-V (iOS data) copied from PVRSP/vcomp/push/tex/fixed into capmsaa1/push/tex/fixed, never into git.
usage: gencapmsaa.py PVRSP"""
import os, shutil, subprocess, sys
sp = sys.argv[1]; cap = os.path.join(sp, 'capmsaa1'); HERE = os.path.dirname(os.path.abspath(__file__))
NDK = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/darwin-x86_64/bin/aarch64-linux-android33-clang')
# (name, options, pairs with / why)
JOBS = [
 ('a1_s1', 'att=1 samples=1', 'baseline single sample'),
 ('a1_s2', 'att=1 samples=2', 'vs a1_s1: samples (no resolve: no readback, dumps only)'),
 ('a1_s4', 'att=1 samples=4', 'vs a1_s2: samples'),
 ('a1_s8', 'att=1 samples=8', 'vs a1_s4: samples (exits 7 "not supported" if 8 is not offered)'),
 ('a1_s2_r', 'att=1 samples=2 resolve=1', 'vs a1_s2: resolve to 1-sample target (picture checked)'),
 ('a1_s4_r', 'att=1 samples=4 resolve=1', 'vs a1_s2_r: samples'),
 ('a1_s8_r', 'att=1 samples=8 resolve=1', 'vs a1_s4_r: samples'),
 ('a1_s1_dc', 'att=1 samples=1 st0=0', 'vs a1_s1: c0 storeOp DONT_CARE (picture FAIL expected)'),
 ('a1_s2_dc', 'att=1 samples=2 st0=0', 'vs a1_s2: c0 storeOp DONT_CARE'),
 ('a1_s2_r_dc', 'att=1 samples=2 resolve=1 st0=0', 'vs a1_s2_r: MSAA c0 DONT_CARE, resolve kept (iOS memoryless MSAA)'),
 ('a1_s4_r_dc', 'att=1 samples=4 resolve=1 st0=0', 'vs a1_s2_r_dc: samples'),
 ('a3_s1', 'att=3 samples=1', 'vs a1_s1: 3 attachments (= vcomp m2v_fixed)'),
 ('a3_s2', 'att=3 samples=2', 'vs a3_s1 / a1_s2: iOS home match (atts=3 samples=2)'),
 ('a3_s2_r_dc', 'att=3 samples=2 resolve=1 st0=0', 'vs a1_s2_r_dc: 3 attachments'),
]
assert len(JOBS) <= 14
os.makedirs(os.path.join(cap, 'push/tex/fixed'), exist_ok=True)
for f in ('tri.vert.spv', 'tri.frag.spv'): shutil.copy(os.path.join(sp, 'vcomp/push/tex/fixed', f), os.path.join(cap, 'push/tex/fixed', f))
for f in ('vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy(os.path.join(sp, 'vcomp/push', f), os.path.join(cap, 'push', f))
r = subprocess.run([NDK, '-O2', '-s', '-Wall', '-Wextra', '-Werror', os.path.join(HERE, '..', 'captrim2v.c'), '-o', os.path.join(cap, 'push/captri'), '-lvulkan', '-lm'], capture_output=True, text=True)
if r.returncode: sys.exit('BUILD FAIL ' + r.stderr)
jobs = ['# capmsaa1: MSAA, m2v fixed pipeline (captrim2v samples=/resolve=/st0=), one variable per pair (pvr/tools/gencapmsaa.py)']
jobs += ['m2v_%s va %s pbin=0 dir=tex/fixed' % (n, o) for n, o, _ in JOBS]
open(os.path.join(cap, 'jobs.txt'), 'w').write('\n'.join(jobs) + '\n')
rd = ['capmsaa1 (prepared by pvr/tools/gencapmsaa.py, NOT run). %d captrim2v jobs, m2v fixed pipeline, vendor compiler, va mode.' % len(JOBS),
      'Why: iOS home renders fixed_vert_lph_spc+fixed_frag_lph_cph at atts=3 samples=2 (hybrid/shadow1 smelt-chain); we have no MSAA.',
      'captri = pvr/captrim2v.c (new samples=/resolve=/st0=, defaults = old behaviour). Quad is pixel-aligned, so resolved pictures equal 1-sample ones.',
      'samples>1 without resolve: NOREADBACK + RESULT FAIL by design (MSAA image cannot be copied); st0=0 without resolve: undefined picture. Dumps are the measurement.']
rd += ['  m2v_%-11s %-32s %s' % (n, o, w) for n, o, w in JOBS]
rd += ['Check: python3 pvr/sh/runcap.py $PVRSP/capmsaa1 --list   Expected run ~2 min (14 draws, ~3 s each + push/pull), phone lock 30.',
 'Run (coordinator only, one line, no script):',
 '  S=/Users/ecemnurerdem/idroid-build/PHONE-STOP; H=/Users/ecemnurerdem/idroid-build/phonelock.sh; export ANDROID_SERIAL=172.19.5.82:5555; PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17; \\',
 '  [ ! -e $S ] && $H take capmsaa1 30 && [ "$(adb shell \'ps -A | grep -c libikernel\' </dev/null | tr -d \'\\r\')" = 0 ] && \\',
 '  (cd /Users/ecemnurerdem/pixel10-powervr-driver && python3 pvr/sh/runcap.py $PVRSP/capmsaa1 --phone /data/local/tmp/smeltcapmsaa1 </dev/null); $H release capmsaa1',
 '  (battery check as capff2/go.sh; runcap stops on hang/reboot/device lost/iOS on.)']
open(os.path.join(cap, 'README.txt'), 'w').write('\n'.join(rd) + '\n')
print(cap)
