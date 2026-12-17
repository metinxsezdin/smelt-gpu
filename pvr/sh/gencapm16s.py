#!/usr/bin/env python3
"""Batch capm16s (prepared 2026-12-18): 16-bit uniform load sweep, one load per shader, one variable per run.
Half alone at byte offsets 0/2/4/6/8 (value 0.375 each, written by captri u1h/u1hoff); ushort alone at byte
0/2/4 (u1h=0.375 writes 0x3600 there) and 34 (high half of the 0.5f at byte 32 = 0x3f00). Other channels 1.0.
Shaders, vertex stage and job format from gencapintr.py; captri = capintr/push/captri (sha256 ef44ca69...).

usage: gencapm16s.py CAPDIR --push-from SP/capintr/push ; then runcap.py CAPDIR --list (no adb here).
"""
import hashlib, os, shutil, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gencapintr import GLSLC, VERT, FH, F16, ubo, word, hbits

RUNS = []
for off in (0, 2, 4, 6, 8):
    RUNS.append(('h_o%d' % off, FH + ubo([(off, F16, 'h')]) + 'void main() {\n  o = vec4(float(u.h), 1.0, 1.0, 1.0);\n}\n',
                 'ubo=1 need16=1 u1h=0.375 u1hoff=%d' % off, [0.375, 1, 1, 1],
                 'one 16-bit uniform load of the half at byte %d + f16->f32 convert (offset field: bytes %d, halves %d, '
                 'words %d + half select); R = 0x60.' % (off, off, off // 2, off // 4)))
for off in (0, 2, 4, 34):
    bits = hbits(0.375) if off != 34 else 0x3f00
    RUNS.append(('s_o%d' % off, FH + ubo([(off, 'uint16_t', 's')]) +
                 'void main() {\n  o = vec4(float(uint(u.s)) * (1.0 / 65536.0), 1.0, 1.0, 1.0);\n}\n',
                 'ubo=1 need16=1' + (' u1h=0.375 u1hoff=%d' % off if off != 34 else ''), [bits / 65536.0, 1, 1, 1],
                 'one 16-bit ushort load at byte %d + u16->f32 convert + mul by 2^-16; value 0x%04x.' % (off, bits)))


def main():
    if len(sys.argv) != 4 or sys.argv[2] != '--push-from': raise SystemExit(__doc__)
    cap, pf = sys.argv[1], sys.argv[3]
    if os.path.exists(cap + '/out'): raise SystemExit('out/ exists: batch already run')
    os.makedirs(cap + '/push/tex', exist_ok=True)
    for f in ('captri', 'vadump_gfx.so', 'fulllog_gfx.so'): shutil.copy2(os.path.join(pf, f), cap + '/push/' + f)
    bad = 0
    with open(cap + '/jobs.txt', 'w') as j, open(cap + '/pred.txt', 'w') as p:
        j.write('# capm16s runs (sh/gencapm16s.py); predictions frozen in pred.txt + pred.sha256 before any run\n')
        p.write('capm16s predictions (written 2026-12-18 before any run). PASS = every covered pixel = expect +-1.\n')
        for n, fs, args, vals, pred in RUNS:
            d = cap + '/push/tex/' + n; os.makedirs(d, exist_ok=True)
            for fn, s, st in (('tri.vert', VERT, 'vert'), ('tri.frag', fs, 'frag')):
                open(d + '/' + fn, 'w').write(s)
                q = subprocess.run([GLSLC, '--target-env=vulkan1.1', '-fshader-stage=' + st, d + '/' + fn, '-o', d + '/' + fn + '.spv'],
                                   capture_output=True, text=True)
                if q.returncode: bad += 1; print(n, fn, q.stderr.strip())
            e = word(vals)
            j.write('%s va %s tol=1 colour=0xc3965a21 expect=0x%08x dir=tex/%s\n' % (n, args, e, n))
            p.write('%s expect=0x%08x values=%s\n  program: %s\n' % (n, e, ' '.join('%g' % v for v in vals), pred))
    h = hashlib.sha256(open(cap + '/pred.txt', 'rb').read()).hexdigest()
    open(cap + '/pred.sha256', 'w').write(h + '  pred.txt\n')
    print(len(RUNS), 'runs', bad, 'compile failures, pred.txt sha256', h)
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
