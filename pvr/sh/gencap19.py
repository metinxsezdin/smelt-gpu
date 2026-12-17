#!/usr/bin/env python3
"""Capture batch 19 (prepared, not run): the four M0 pass shapes (M0-NOTES 6) in fulllog "log" mode, so the 3D command
and every buffer of a multi-attachment pass are captured together (ATTACH-NOTES 11), at 32, 64 and 128 pixels (tile
count). captri4 (pvr/captri4.c). usage: gencap19.py OUTDIR [--spv]
Refuses an OUTDIR that already holds out/, runs.txt or another batch's jobs (folders are never shared between batches).
Blend in captri is per pass, not per attachment: B_add uses additive blending on every attachment (c2 stored so the
R32F result can be read); the M0 pipelines blend only c2. Noted, not hidden.
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G
from gentex import K

V4 = G.V4
O3 = [(0, 'vec4'), (1, 'vec4'), (2, 'float')]
O2 = [(0, 'vec4'), (1, 'vec4')]
B3 = 'natt=3 attfmts=rgba16f,r32f format=bgra8 trmask=6'
J = []
def run(name, args, fr): J.append((name, args + ' colour=0x%08x' % K, fr))
for sz in (32, 128): run('single_%d' % sz, 'size=%d' % sz, G.FRAG_PC)
for sz in (32, 64, 128):
    run('A_bgra8_mh_%d' % sz, 'natt=2 attfmts=rgba16f format=bgra8 trmask=2 size=%d' % sz, G.frag(O2, 'o = p.c; o1 = %s;' % V4))
    run('B_bgra8ld_mh_mr_%d' % sz, B3 + ' ldmask=1 pos=2 size=%d' % sz, G.frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4))
    run('D_h_mh_mr_%d' % sz, 'fmt0=rgba16f natt=3 attfmts=rgba16f,r32f trmask=6 nocheck=1 size=%d' % sz, G.frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4))
for sz in (32, 128):
    run('C_hld_mh_%d' % sz, 'fmt0=rgba16f natt=2 attfmts=rgba16f trmask=2 ldmask=1 pos=2 nocheck=1 size=%d' % sz, G.frag(O2, 'o = p.c; o1 = %s;' % V4))
    run('B_add_r32_%d' % sz, 'natt=3 attfmts=rgba16f,r32f format=bgra8 trmask=2 blend=2 readatt=2 tol=1 size=%d' % sz, G.frag(O3, 'o = p.c; o1 = %s; o2 = 0.25;' % V4))
run('B_premul_32', B3 + ' ldmask=1 pos=2 blend=3 tol=1', G.frag(O3, 'o = vec4(0.25, 0.125, 0.0625, 0.5); o1 = %s; o2 = 0.75;' % V4))
run('B_clear_32', B3, G.frag(O3, 'o = p.c; o1 = %s; o2 = 0.75;' % V4))


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    out = os.path.abspath(a[0])
    if os.path.exists(os.path.join(out, 'out')) or os.path.exists(os.path.join(out, 'runs.txt')):
        print('refused: %s already holds captures' % out); return 1
    jf = os.path.join(out, 'jobs.txt')
    if os.path.exists(jf) and not all(l.split()[0] in {n for n, _, _ in J} or l.split()[0].startswith(('s0_', 'sA', 'sC', 'sD')) for l in open(jf) if l.strip()):
        print('refused: %s holds another batch\'s jobs' % jf); return 1
    import shutil, subprocess
    td = os.path.join(out, 'push', 'tex')
    if os.path.isdir(td): shutil.rmtree(td)
    os.makedirs(td); bad = 0
    with open(jf, 'w') as j:
        for n, args, fr in J:
            d = os.path.join(td, n); os.makedirs(d)
            for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', fr, 'frag')):
                open(os.path.join(d, fn), 'w').write(src)
                if '--spv' in a:
                    p = subprocess.run([G.GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, fn), '-o', os.path.join(d, fn + '.spv')], capture_output=True, text=True)
                    bad += p.returncode != 0
            j.write('%s log %s dir=tex/%s\n' % (n, args, n))
    print('%d runs, %d compile failures' % (len(J), bad)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
