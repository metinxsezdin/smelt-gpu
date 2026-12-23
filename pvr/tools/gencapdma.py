#!/usr/bin/env python3
"""gencapdma.py OUT: capture package for a kernel's shared-data program with 1 to 8 DMAs and more, of different lengths and places. OUT must not exist.
Our own GLSL kernels, pvr/capdma.c as push/captri. Writes jobs.txt, README.txt, pred.txt, pred.json, pred.sha256. Read by smelt-cmd's test
compute::tests::every_capture_word_for_word."""
import hashlib, json, os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.join(HERE, '..', 'sh')); sys.path.insert(0, HERE)
import gencapmix as M, gencapluma as L
# name, buffers of each set, push words
J = [('n%d' % s, [1] * s, 0) for s in range(1, 9)]
J += [('u_4', [4], 0), ('u_124', [1, 2, 4], 0), ('u_421', [4, 2, 1], 0), ('u_333', [3, 3, 3], 0), ('u_12345', [1, 2, 3, 4, 5], 0), ('u_8', [8], 0)]
J += [('p_1', [1], 1), ('p_4', [1], 4), ('p_32', [1], 32), ('p_4_n2', [1, 1], 4), ('p_16_n3', [1, 2, 1], 16), ('p_4_n4', [2, 1, 1, 1], 4), ('p_32_n7', [1] * 7, 32)]


def kernel(u, push):
    s = '#version 450\nlayout(local_size_x = 64) in;\nlayout(set = 0, binding = 0) buffer O { uint w[]; } o;\n'
    names = [(k, i + (k == 0)) for k, n in enumerate(u) for i in range(n)]
    for k, i in names: s += 'layout(set = %d, binding = %d) readonly buffer A%d_%d { uint w[]; } a%d_%d;\n' % (k, i, k, i, k, i)
    if push: s += 'layout(push_constant) uniform P { uint p[%d]; } c;\n' % push
    s += 'void main() {\n  uint i = gl_GlobalInvocationID.x;\n  uint r = 3u * i + 1u;\n'
    for k, i in names: s += '  r += a%d_%d.w[i];\n' % (k, i)
    for j in range(push): s += '  r += c.p[%d] * (i + %du);\n' % (j, j)
    return s + '  o.w[i] = r;\n}\n'


README = '''capdma (prepared 2026-12-23, NOT run). The vendor's shared-data programs with more or fewer DMAs, by pvr/tools/gencapdma.py.
%(n)d jobs, all va, compute, our own small kernels. iOS must be off. No submit of ours: the vendor's driver sends one kick a job.
n1..n8: 1 to 8 descriptor sets of one buffer (n1: two); u_*: sets of different lengths; p_*: push constants of 1 to 32 words, alone and with more sets.

Predictions, frozen before the run: the kernel blocks (capluma's rules), and of the shared data, checked by smelt-cmd's test: each DMA's source in the first free pair of
data words, its control in the first free word, then the program's start; K0 = those words / 4; word 6 = the common store the DMAs fill / 16, rounded up.
Open: how many DMAs each job gets (the driver may join two), their lengths and places.

Must show: every job `RESULT PASS` (or SKIP by name for a device limit). On the Mac with KosmicKrisp: see the note in COMPUTE-NOTES.md.
Run:
  export ANDROID_SERIAL=172.19.5.82:5555; PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/capdma && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/capdma --phone /data/local/tmp/smeltcapdma
with the lock, PHONE-STOP and iOS check of AGENTS.md around it.
'''


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith('-'): print(__doc__); return 2
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    bad, lines, preds, pj = 0, [], [], {}
    for n, u, push in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        open(os.path.join(d, 'tri.comp'), 'w').write(kernel(u, push)); bad += M.glslc(os.path.join(d, 'tri.comp'), 'comp')
        for x in ('tri.vert.spv', 'tri.frag.spv'): open(os.path.join(d, x), 'wb').close()  # runcap --list asks for them
        lines.append('%s va sets=%d u=%s%s dir=tex/%s' % (n, len(u), ','.join(map(str, u)), ' push=%d' % push if push else '', n))
        pj[n] = L.predict(L.job('x', l=(64, 1, 1)))
        for c in pj[n]: c['rule'] = c['rule'].replace('guess for y, z > 1: ', 'capluma: ').replace('guess: ', 'capluma: ')
        preds.append('%s RESULT PASS' % n)
        preds += ['  %d blocks (%s)' % (x['blocks'], x['rule']) if 'blocks' in x else '  kernel %(kernel)d word %(word)d & %(mask)s = %(value)s (%(rule)s)' % x for x in pj[n]]
    bad += M.tool('capdma.c', os.path.join(out, 'push', 'captri'))
    M.finish(out, lines, preds, 'capdma compute')
    json.dump(pj, open(os.path.join(out, 'pred.json'), 'w'), indent=0)
    open(os.path.join(out, 'jobs.txt'), 'w').write('# capdma compute (pvr/tools/gencapdma.py)\n' + ''.join(l + '\n' for l in lines))
    h = [hashlib.sha256(open(os.path.join(out, f), 'rb').read()).hexdigest() for f in ('pred.txt', 'pred.json')]
    open(os.path.join(out, 'pred.sha256'), 'w').write('%s  pred.txt\n%s  pred.json\n' % tuple(h))
    open(os.path.join(out, 'README.txt'), 'w').write(README % dict(n=len(lines)))
    print('%d runs, %d failures, pred sha256 %s' % (len(lines), bad, h[0])); return 1 if bad else 0


if __name__ == '__main__': sys.exit(main())
