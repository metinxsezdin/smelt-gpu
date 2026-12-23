#!/usr/bin/env python3
"""gencapluma.py OUT: capture package for what iOS's two UI compute kernels need (VULKAN-FREE-PLAN step 7). OUT must not exist.
Our own GLSL kernels, pvr/capluma.c as push/captri, vadump/fulllog libraries of capfmt. Writes jobs.txt, README.txt, pred.txt, pred.json, pred.sha256.
From the call recording run1: compute_average_luma = 2x1x1 groups of 32x32x1 threads, 16384 bytes of threadgroup memory, one picture, two buffers; then
compute_sum_luma = one group of one thread, 16 bytes, which reads the buffer the first wrote (10 of 10 encoders, one of them with 1x1x1 groups).
One thing changes at a time against s_8x8x1 (one group of 8x8 threads, nothing else)."""
import hashlib, json, os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, os.path.join(HERE, '..', 'sh'))
import gencapmix as M


def job(name, l=(8, 8, 1), g=(1, 1, 1), sh=0, n=1, bar=0, tex=0, t=(64, 32), two=0, modes=('va',)):
    return dict(name=name, l=l, g=g, sh=sh, n=n, bar=bar, tex=tex, t=t, two=two, modes=modes)


BOTH = ('va', 'log')
J = [job('s_%dx%dx%d' % l, l=l, modes=BOTH if l in ((8, 8, 1), (32, 32, 1)) else ('va',)) for l in (
    (8, 8, 1), (32, 1, 1), (1, 1, 1), (32, 2, 1), (32, 32, 1), (16, 16, 1), (3, 5, 1), (5, 3, 1), (4, 4, 4), (2, 3, 5), (8, 1, 8))]
J += [job('g_%dx%dx%d' % g, g=g) for g in ((2, 1, 1), (1, 2, 1), (1, 3, 1), (1, 7, 1), (1, 1, 2), (1, 1, 3), (1, 1, 5), (2, 3, 5))]
J += [job('m_%d' % (4 * w), sh=w, modes=BOTH if w == 4096 else ('va',)) for w in (64, 128, 256, 1024, 4096)]
J += [job('m_16_one', l=(1, 1, 1), sh=4), job('m_4096_32x32', l=(32, 32, 1), sh=1024), job('m_16384_32x32', l=(32, 32, 1), sh=4096)]
J += [job('d_2', n=2), job('d_3', n=3), job('d_2_bar', n=2, bar=1, modes=BOTH), job('d_3_bar', n=3, bar=1)]
J += [job('t_lin_64x32', tex=1), job('t_lin_128x64', tex=1, t=(128, 64)), job('t_lin_780x64', tex=1, t=(780, 64)), job('t_opt_64x32', tex=2)]
J += [job('ios', l=(32, 32, 1), g=(2, 1, 1), sh=4096, tex=1, two=1, modes=BOTH), job('ios_opt', l=(32, 32, 1), g=(2, 1, 1), sh=4096, tex=2, two=1)]


def kernel(j):
    (x, y, z), (gx, gy, gz) = j['l'], j['g']; t = x * y * z
    s = '#version 450\nlayout(local_size_x = %d, local_size_y = %d, local_size_z = %d) in;\nlayout(set = 0, binding = 0) buffer B { uint w[]; } b;\n' % (x, y, z)
    if j['sh']: s += 'shared uint s[%d];\n' % j['sh']
    if j['tex']: s += 'layout(set = 0, binding = 1) uniform sampler2D t;\n'
    s += 'void main() {\n  uvec3 p = gl_GlobalInvocationID;\n  uint i = p.x + %du * (p.y + %du * p.z);\n  uint r = 3u * i + 1u;\n' % (x * gx, y * gy)
    if j['sh']:
        k = j['sh'] // t
        s += '  uint l = gl_LocalInvocationIndex;\n  s[l * %du] = 5u * i + 7u;\n  barrier();\n  r += s[((l + 1u) %% %du) * %du];\n' % (k, t, k)
    if j['tex']:
        s += '  uvec4 c = uvec4(texelFetch(t, ivec2(p.xy %% uvec2(%du, %du)), 0) * 255.0 + 0.5);\n  r += c.r | c.g << 8 | c.b << 16 | c.a << 24;\n' % j['t']
    return s + '  b.w[i] = r;\n}\n'


SUM = '''#version 450
layout(local_size_x = 1) in;
layout(set = 0, binding = 0) buffer B { uint w[]; } b;
shared uint s[4];
void main() {
  for (uint k = 0u; k < 4u; k++) s[k] = 0u;
  for (uint k = 0u; k < 64u; k++) s[k & 3u] += b.w[k];
  b.w[4096] = s[0] + s[1] + s[2] + s[3];
}
'''


def predict(j):
    """What the rules say of the stream, before the run. Known from 13 captures: only the x parts, one group size field, no memory, no barrier."""
    def kern(k, l, g, sh):
        t = l[0] * l[1] * l[2]; c = []
        def p(word, mask, value, rule): c.append(dict(kernel=k, word=word, mask='%#x' % mask, value='%#x' % value, rule=rule))
        p(3, 0xffffffff, g[0] - 1, 'known: groups x - 1')
        p(4, 0xffffffff, g[1] - 1, 'guess: groups y - 1'); p(5, 0xffffffff, g[2] - 1, 'guess: groups z - 1')
        p(7, 0x3ff00000, (l[0] - 1) << 20, 'known: threads x - 1 at bit 20')
        p(7, 0x000ffc00, (l[1] - 1) << 10, 'guess: threads y - 1 at bit 10'); p(7, 0x000003ff, l[2] - 1, 'guess: threads z - 1 at bit 0')
        p(6, 0xfc000000, (t & 63) << 26, 'guess for y, z > 1: all threads of the group mod 64, not only x')
        p(0, 1 << 20, (t >= 128) << 20, 'guess for y, z > 1: set from 128 threads on, all of them')
        if not sh and not j['tex']: p(6, 0x03ffffff, 0x1001, 'known: our own kernels, no threadgroup memory')
        return c
    c = []
    for k in range(j['n']): c += kern(k, j['l'], j['g'], j['sh'])
    # A barrier may be a block of its own: no prediction for its shape, so none for what lies behind it.
    if j['bar']: c = [x for x in c if x['kernel'] == 0]
    if not j['bar'] and not j['two']: c.append(dict(blocks=2 * j['n'] + 3, rule='known for 1 and 2 dispatches: two blocks each and three at the end'))
    return c


README = '''capluma (prepared 2026-12-23, NOT run). Vendor captures for iOS's two UI compute kernels (VULKAN-FREE-PLAN.md step 7), by pvr/tools/gencapluma.py.
%(n)d jobs (%(va)d va, %(log)d log), all compute, our own small kernels; iOS must be off. No picture on the screen, no submit of ours: the vendor's driver sends them.
Each job sends one kick (t_opt_64x32, ios_opt: a copy before it). capcw6's 8 jobs of the same kind took 16 s: 1 to 2 minutes.
Tried on the Mac: all 37 va jobs PASS on KosmicKrisp; on SwiftShader 32 PASS and 5 SKIP (16 KiB of threadgroup memory is above its limit). Nothing ran on the phone.

Question of each group (one thing changes at a time against s_8x8x1):
  s_*  threads a group in y and z: where they stand in the kernel block (words 6, 7, K0 bit 20)
  g_*  groups in y and z (words 4, 5)
  m_*  threadgroup memory, 256 B to 16 KiB at 64 threads; 16 B at one; 4 and 16 KiB at 1024: which word holds it. NO PREDICTION: nothing captured says
  d_*  1, 2, 3 dispatches with and without a compute-to-compute barrier: what a barrier adds to the stream. NO PREDICTION of its shape
  t_*  a picture read by a kernel, in rows (3 sizes) and in the driver's own layout: the shared-data program's further DMAs, word 6 of the blocks
  ios  both kernels' shapes at once: 2x1 groups of 32x32, 16 KiB, a picture; barrier; one thread, 16 bytes, which reads the first one's result
  *_log  the same job with fulllog: the KickCDM command (129.8), which the va dumps do not hold

Must show: every job `RESULT PASS` (or SKIP by name for a device limit), exit 0. Stops by itself on iOS, reboot, exit >= 124, device lost (runcap.py).
Predictions pred.txt / pred.json, frozen in pred.sha256 before the run. Do not make the folder again after it.
After the run, on the Mac:  python3 pvr/tools/lumaread.py CAPDIR      (the streams and the score)

Run:
  export ANDROID_SERIAL=172.19.5.82:5555; PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/capluma && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/capluma --phone /data/local/tmp/smeltcapluma
with the lock, PHONE-STOP and iOS check of AGENTS.md around it. `--list` checks the package without the phone.
'''


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith('-'): print(__doc__); return 2
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    bad, lines, preds, pj = 0, [], [], {}
    for j in J:
        d = os.path.join(out, 'push', 'tex', j['name']); os.makedirs(d)
        open(os.path.join(d, 'tri.comp'), 'w').write(kernel(j)); bad += M.glslc(os.path.join(d, 'tri.comp'), 'comp')
        if j['two']: open(os.path.join(d, 'tri2.comp'), 'w').write(SUM); bad += M.glslc(os.path.join(d, 'tri2.comp'), 'comp')
        for x in ('tri.vert.spv', 'tri.frag.spv'): open(os.path.join(d, x), 'wb').close()  # runcap --list asks for them
        a = 'l=%d,%d,%d g=%d,%d,%d' % (j['l'] + j['g'])
        if j['sh']: a += ' sh=%d' % j['sh']
        if j['n'] > 1: a += ' n=%d' % j['n']
        if j['bar']: a += ' bar=1'
        if j['tex']: a += ' tex=%d t=%d,%d' % ((j['tex'],) + j['t'])
        if j['two']: a += ' two=1'
        for m in j['modes']: lines.append('%s%s %s %s dir=tex/%s' % (j['name'], '' if m == 'va' else '_log', m, a, j['name']))
        pj[j['name']] = predict(j)
        preds.append('%s RESULT PASS' % j['name'])
        for c in pj[j['name']]:
            preds.append('  %d blocks (%s)' % (c['blocks'], c['rule']) if 'blocks' in c else '  kernel %(kernel)d word %(word)d & %(mask)s = %(value)s (%(rule)s)' % c)
    bad += M.tool('capluma.c', os.path.join(out, 'push', 'captri'))
    M.finish(out, lines, preds, 'capluma compute')
    json.dump(pj, open(os.path.join(out, 'pred.json'), 'w'), indent=0)
    open(os.path.join(out, 'jobs.txt'), 'w').write('# capluma compute (pvr/tools/gencapluma.py)\n' + ''.join(l + '\n' for l in lines))
    h = [hashlib.sha256(open(os.path.join(out, f), 'rb').read()).hexdigest() for f in ('pred.txt', 'pred.json')]
    open(os.path.join(out, 'pred.sha256'), 'w').write('%s  pred.txt\n%s  pred.json\n' % tuple(h))
    logs = sum('_log log ' in l for l in lines)
    open(os.path.join(out, 'README.txt'), 'w').write(README % dict(n=len(lines), va=len(lines) - logs, log=logs))
    print('%d runs, %d failures, pred sha256 %s' % (len(lines), bad, h[0])); return 1 if bad else 0


if __name__ == '__main__': sys.exit(main())
