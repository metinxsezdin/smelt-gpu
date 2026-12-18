"""gencw6.py OUT: capcw6 compute batch (CDM kernel word 6, COMPUTE-NOTES). Same kernel as capmix2c (pvr/sh/gencapmix.py),
only local_size_x varies (1, 8, 16 again, 32, 256, 512, 1024) plus gs 32 at 1 group, so word 6 is seen at >=3 new
group sizes with one fixed kernel (capmix2c: gs16 0x40001001, gs64/128 0x1001; gs32 never seen with this kernel)."""
import os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'sh'))
import gencapmix as M

CJ = [('w_gs%d_x%d' % (gs, gx), gs, gx) for gs, gx in ((1, 7), (8, 7), (16, 7), (32, 7), (32, 1), (256, 7), (512, 7), (1024, 7))]


def main():
    if len(sys.argv) != 2: print(__doc__); return 1
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    bad = 0
    for n, gs, gx in CJ:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        open(os.path.join(d, 'tri.comp'), 'w').write(M.COMP % gs); bad += M.glslc(os.path.join(d, 'tri.comp'), 'comp')
        for x in ('tri.vert.spv', 'tri.frag.spv'): open(os.path.join(d, x), 'wb').close()  # runcap --list placeholders
    bad += M.tool('capcompg.c', os.path.join(out, 'push', 'captri'))
    h = M.finish(out, ['%s va gs=%d gx=%d dir=tex/%s' % (n, gs, gx, n) for n, gs, gx in CJ],
                 ['%s RESULT PASS; words 0..%d = 3i+1 (last 0x%08x), rest unchanged' % (n, gs * gx - 1, 3 * (gs * gx - 1) + 1) for n, gs, gx in CJ],
                 'capcw6 compute (pvr/tools/gencw6.py)')
    print('%d runs, %d failures, pred sha256 %s' % (len(CJ), bad, h)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
