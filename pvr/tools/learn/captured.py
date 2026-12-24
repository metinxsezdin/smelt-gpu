"""Writes the files of compiler/src/captured.rs from captures of our own shaders: captured.py OUTDIR [--table]. The words stay outside of git; --table prints their names, lengths and sums."""
import concurrent.futures, inspect, sys, os, struct
sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')]
import wordcheck
FROM = [('rounded-product-blended', 'plain_cs_xr_f_bl_h0921'), ('rounded-product', 'plain_cs_xr_f_h0921'), ('dither-blended', 'plain_dither_xr_f_bl_h0921_q1'), ('dither', 'plain_dither_xr_f_h0921_q1'),
        ('dither-clamped-blended', 'plain_dither_cl_xr_f_bl_h0921_q1')]


def fnv(b):
    h = 0xcbf29ce484222325
    for x in b: h = (h ^ x) * 0x100000001b3 & (1 << 64) - 1
    return h


def main(out, table):
    os.makedirs(out, exist_ok=True)
    for name, cap in FROM:
        w = wordcheck.capture('%s/twins4/out/%s.va.ta3d' % (os.environ['PVRSP'], cap))['program']; b = struct.pack('<%dI' % len(w), *w); h = '%016x' % fnv(b)
        open('%s/captured-%s.bin' % (out, name), 'wb').write(b)
        if table: print('    ("%s", %d, 0x%s),' % (name, len(w), '_'.join(h[i:i + 4] for i in range(0, 16, 4))))


if __name__ == '__main__': main(sys.argv[1], '--table' in sys.argv)
