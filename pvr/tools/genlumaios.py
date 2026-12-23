#!/usr/bin/env python3
"""genlumaios.py OUT: capture package for the vendor's programs of iOS's two UI compute kernels (VULKAN-FREE-PLAN step 7), after capluma. OUT must not exist
and must lie outside any repository: push/tex/*/ holds metal2vulkan's modules of iOS's kernels ($PVRSP/vcomp/compute), which never go into git.
Program pvr/lumaios.c as push/captri. Writes jobs.txt, README.txt, pred.txt, pred.json, pred.sha256 (tools/lumaread.py scores them)."""
import hashlib, json, os, shutil, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.join(HERE, '..', 'sh')); sys.path.insert(0, HERE)
import gencapmix as M, gencapluma as L
SPV = os.path.join(os.environ.get('PVRSP', '/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17'), 'vcomp', 'compute')
# name, arguments, groups in x of the first kernel. 280x12 and 196x10 are the recording's pictures (RGBA16F 7 of 10, BGRA8 3 of 10).
J = [('l_16f', '', 2), ('l_8', 'fmt=8', 2), ('l_16f_box', 'box=3,1,201,11', 2), ('l_16f_one', 't=196,10 box=0,0,196,10 g=1', 1), ('l_16f_big', 't=780,64 box=100,5,600,37', 2)]
LOGS = ('l_16f', 'l_16f_one', 'l_8')

README = '''lumaios (prepared 2026-12-23, NOT run). The vendor's programs of iOS's compute_average_luma and compute_sum_luma, made from metal2vulkan's modules and bound as
iDroid's runtime binds them; one kick each: the first kernel, a barrier, the second. By pvr/tools/genlumaios.py.
%(n)d jobs (%(va)d va, %(log)d log). iOS must be off. No submit of ours: the vendor's driver sends them. capluma's 42 jobs of the same kind all passed.
THE FOLDER HOLDS iOS CODE (push/tex/*/*.spv) AND, AFTER THE RUN, VENDOR CODE: never into git.

What for: the memory of these captures is the input of our own job for the two kernels (smelt-cmd, example luma_run): programs, their data and the constants
are the vendor's, the control stream, the shared-data programs and the firmware's command are ours.
Predictions pred.txt / pred.json, frozen before the run: the kernel blocks by the rules of capluma (group sizes, counts, threads, 16 KiB = 4 pages).
Open, no prediction: K0's unified size of each kernel, the shared-data DMAs, word 16 of the firmware's command (2 in capluma's `ios`, 0 elsewhere).

Must show: every job `RESULT PASS`, exit 0. The sums are worked out by the program; tried on the Mac with KosmicKrisp: PASS.
After the run:  python3 pvr/tools/lumaread.py CAPDIR

Run:
  export ANDROID_SERIAL=172.19.5.82:5555; PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/lumaios && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/lumaios --phone /data/local/tmp/smeltlumaios
with the lock, PHONE-STOP and iOS check of AGENTS.md around it.
'''


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith('-'): print(__doc__); return 2
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    d = out
    while d != '/':
        if os.path.exists(os.path.join(d, '.git')): print('refused: %s lies in a repository' % out); return 1
        d = os.path.dirname(d)
    bad, lines, preds, pj = 0, [], [], {}
    os.makedirs(os.path.join(out, 'push', 'tex', 'ios'))
    for a, b in (('compute_average_luma', 'avg'), ('compute_sum_luma', 'sum')): shutil.copy(os.path.join(SPV, a + '.comp.spv'), os.path.join(out, 'push', 'tex', 'ios', b + '.comp.spv'))
    for x in ('tri.vert.spv', 'tri.frag.spv'): open(os.path.join(out, 'push', 'tex', 'ios', x), 'wb').close()  # runcap --list asks for them
    for n, a, g in J:
        lines.append('%s va %s dir=tex/ios' % (n, a or 'g=2'))
        if n in LOGS: lines.append('%s_log log %s dir=tex/ios' % (n, a or 'g=2'))
        c = [x for x in L.predict(L.job('x', l=(32, 32, 1), g=(g, 1, 1), sh=4096, two=1)) if 'blocks' not in x]
        c.append(dict(kernel=0, word=6, mask='0x3ffffff', value='0x1009', rule='capluma: 16 KiB are 4 pages of 4 KiB in bits 1-3'))
        c += [dict(x, kernel=1) for x in L.predict(L.job('x', l=(1, 1, 1), g=(1, 1, 1), sh=4, two=1)) if 'blocks' not in x]
        c.append(dict(kernel=1, word=6, mask='0x3ffffff', value='0x1001', rule='capluma: up to 1 KiB the field is 0'))
        c.append(dict(blocks=9, rule='capluma: two blocks a dispatch, two for the barrier, three at the end'))
        for x in c: x['rule'] = x['rule'].replace('guess for y, z > 1: ', 'capluma: ').replace('guess: ', 'capluma: ')
        pj[n] = c; preds.append('%s RESULT PASS' % n)
        preds += ['  %d blocks (%s)' % (x['blocks'], x['rule']) if 'blocks' in x else '  kernel %(kernel)d word %(word)d & %(mask)s = %(value)s (%(rule)s)' % x for x in c]
    bad += M.tool('lumaios.c', os.path.join(out, 'push', 'captri'))
    M.finish(out, lines, preds, 'lumaios compute')
    json.dump(pj, open(os.path.join(out, 'pred.json'), 'w'), indent=0)
    open(os.path.join(out, 'jobs.txt'), 'w').write('# lumaios compute (pvr/tools/genlumaios.py)\n' + ''.join(l + '\n' for l in lines))
    h = [hashlib.sha256(open(os.path.join(out, f), 'rb').read()).hexdigest() for f in ('pred.txt', 'pred.json')]
    open(os.path.join(out, 'pred.sha256'), 'w').write('%s  pred.txt\n%s  pred.json\n' % tuple(h))
    logs = sum(' log ' in l for l in lines)
    open(os.path.join(out, 'README.txt'), 'w').write(README % dict(n=len(lines), va=len(lines) - logs, log=logs))
    print('%d runs, %d failures, pred sha256 %s' % (len(lines), bad, h[0])); return 1 if bad else 0


if __name__ == '__main__': sys.exit(main())
