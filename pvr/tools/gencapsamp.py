#!/usr/bin/env python3
"""gencapsamp.py: prepare capsamp1 (NOT run): captri19 (CONFIG6) sampler jobs, each one sampler setting changed from
the cap6 base (tex=1 texw=4 texh=4 pattern=grad, nearest, repeat, mipmode nearest, aniso 1, maxlod 0, lodbias 0).
Includes the 10 solver jobs ($PVRSP/solver/jobs.txt, nextjobs.py) and adds values so each setting has >= 3 values.
captri/.so and the k00_base shaders come from $PVRSP/cap6/push. No expect=: the sampler words are the measurement.
usage: gencapsamp.py PVRSP   (writes PVRSP/capsamp1/{push,jobs.txt,README.txt})"""
import os, shutil, sys
sp = sys.argv[1]; cap = os.path.join(sp, 'capsamp1'); src = os.path.join(sp, 'cap6/push')
BASE = 'tex=1 texw=4 texh=4 pattern=grad'
# (setting, values besides the base value); 1-bit Vulkan fields only have one other value
SET = [('aniso', ['2', '4', '8', '16']), ('maxlod', ['1.0', '2.0', '4.0']), ('lodbias', ['-1.0', '0.5', '2.0']),
       ('magf', ['linear']), ('minf', ['linear']), ('mipmode', ['linear']),
       ('addru', ['1', '2', '3']), ('addrv', ['1', '2', '3'])]
def nm(k, v): return 'sp_%s_%s' % (k, v.replace('-', 'm').replace('.', 'p'))
jobs = ['# capsamp1: sampler fields, each job = sp_base + one setting (captri19 CONFIG6); NOT run',
        'sp_base va %s dir=tex/sp_base' % BASE]
for k, vs in SET:
    for v in vs: jobs.append('%s va %s %s=%s dir=tex/%s' % (nm(k, v), BASE, k, v, nm(k, v)))
os.makedirs(os.path.join(cap, 'push/tex'), exist_ok=True)
for f in ('captri', 'vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy(os.path.join(src, f), os.path.join(cap, 'push', f))
for j in jobs[1:]:
    d = os.path.join(cap, 'push/tex', j.split()[0])
    if os.path.isdir(d): shutil.rmtree(d)
    shutil.copytree(os.path.join(src, 'tex/k00_base'), d)
open(os.path.join(cap, 'jobs.txt'), 'w').write('\n'.join(jobs) + '\n')
rd = ['capsamp1 (prepared by pvr/tools/gencapsamp.py, NOT run). %d captri19 jobs: sp_base + one sampler setting each.' % (len(jobs) - 1),
 'Values per setting incl. base: aniso 1/2/4/8/16, maxlod 0/1/2/4, lodbias 0/-1/0.5/2, addru 0-3 (addrv 0), addrv 0-3 (addru 0).',
 '1-bit in Vulkan (2 values only, cannot reach 3): magf, minf, mipmode (nearest|linear). 4x4 texture has 1 level: maxlod/lodbias/mip only change sampler words, not the picture.',
 'captri, .so, shaders = cap6/push (k00_base). aniso>1 needs samplerAnisotropy (captri prints FAIL if missing).',
 'Check: python3 pvr/sh/runcap.py $PVRSP/capsamp1 --list   Expected run ~2 min, phone lock 30.',
 'Run (coordinator only, one line, no script):',
 '  S=/Users/ecemnurerdem/idroid-build/PHONE-STOP; H=/Users/ecemnurerdem/idroid-build/phonelock.sh; export ANDROID_SERIAL=172.19.5.82:5555; PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17; \\',
 '  [ ! -e $S ] && $H take capsamp1 30 && [ "$(adb shell \'ps -A | grep -c libikernel\' </dev/null | tr -d \'\\r\')" = 0 ] && \\',
 '  (cd /Users/ecemnurerdem/pixel10-powervr-driver && python3 pvr/sh/runcap.py $PVRSP/capsamp1 --phone /data/local/tmp/smeltcapsamp1 </dev/null); $H release capsamp1',
 '  (battery check as capff2/go.sh; runcap stops on hang/reboot/device lost/iOS on.)']
open(os.path.join(cap, 'README.txt'), 'w').write('\n'.join(rd) + '\n')
print(cap)
