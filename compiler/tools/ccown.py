#!/usr/bin/env python3
"""Turns the compiled run list (written by `SMELT_CCOWN_OUT=DIR cargo test --test backend_e2e`) into files for the phone.
usage: ccown.py DIR TRI_VA_BIN
  NAME.frag   -> NAME.patch   for `rawtri --kick KICK 0 --patch NAME.patch --expect EXPECT`
                 old words are read from TRI_VA_BIN (vendor data: keep the patch files out of the repository);
                 words past the 15-word base program must be zero there (the patch grows the program into them)
  NAME.groups -> NAME.bin     for `rawcompute --submit 0xffffff NAME.bin NAME.txt` (NAME.txt is written by the test)
                 the batch 3 shell comes from pvr/tools/asm.py (vendor code read at run time); checked offline with
                 aluown.check, and NAME.txt is compared with aluown.run_model (an independent model of the shell)."""
import os, struct, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..', 'pvr', 'tools'))
import asm, aluown

FRAG = 0xe000249680
BUF_END = 0xe00024a000      # end of the prepared USC buffer that holds the fragment program

def load(p):
    d = open(p, 'rb').read(); o = 0; B = []
    while o < len(d):
        va, ln, fl = struct.unpack('<QQQ', d[o:o + 24]); o += 24; B.append((va, d[o:o + ln])); o += ln
    return B

def words(B, a, n):
    for va, x in B:
        if va <= a and a + 4 * n <= va + len(x): return list(struct.unpack('<%dI' % n, x[a - va:a - va + 4 * n]))
    raise SystemExit('address %#x not in the dump' % a)

MODEL = {  # aluown.run_model ops for each kernel (T0 is added by run_model)
    'k1_sub_d7': [('sub', 4, 5, 7, 2)], 'k2_add_d7': [('add', 4, 5, 7, None)],
    'k3_mad_d7': [('mul', 4, 5, 7, None), ('sub', 2, 3, 0, 2), ('add', 6, 7, 7, None)],
    'k4_mul_d8': [('mul', 2, 7, 8, None)], 'k5_rsub_d5': [('sub', 1, 8, 5, 1)],
}

def main():
    d, tri = sys.argv[1], sys.argv[2]
    B = load(tri)
    base = words(B, FRAG, 15)
    free = words(B, FRAG + 60, (BUF_END - FRAG - 60) // 4)
    assert not any(free), 'USC words after the base fragment program are not zero'
    for f in sorted(os.listdir(d)):
        p = os.path.join(d, f); n = f.rsplit('.', 1)[0]
        if f.endswith('.frag'):
            kv = dict(l.split(' ', 1) for l in open(p).read().splitlines())
            w = [int(x, 16) for x in kv['words'].split()]
            old = base + [0] * max(0, len(w) - 15)
            assert len(w) >= 15 and FRAG + 4 * len(w) <= BUF_END
            L = ['# %s: compiled by smelt-shaderc (compiler/tests/frag/%s.ll), %d words (base 15); group confidence %s'
                 % (n, n, len(w), kv['groups']),
                 '# rawtri --kick %s 0 --patch %s.patch --expect %s' % (kv['kick'], n, kv['expect'])]
            ch = [i for i in range(len(w)) if w[i] != old[i]] or [0]
            for i in ch: L.append('%x 1 %08x %08x' % (FRAG + 4 * i, old[i], w[i]))
            open(os.path.join(d, n + '.patch'), 'w').write('\n'.join(L) + '\n')
            print('%-12s %2d words, %2d changed, kick %s expect %s  [%s]' % (n, len(w), len(ch) if w != old else 0, kv['kick'], kv['expect'], kv['confidence']))
        elif f.endswith('.groups'):
            gs = [bytes.fromhex(l.split()[0]) for l in open(p).read().splitlines()]
            code = asm.build('sub_3_4', gs)
            errs = aluown.check(n, code, gs)
            open(os.path.join(d, n + '.bin'), 'wb').write(code)
            exp = [int(x, 16) for x in open(os.path.join(d, n + '.txt')).read().split()]
            mdl = aluown.run_model(MODEL[n])
            same = exp == mdl
            print('%-12s code %d bytes, offline checks %s, expected words = aluown.run_model: %s'
                  % (n, len(code.rstrip(b'\0')), 'OK' if not errs else errs, same))
            if not same: print('   first difference at', next(i for i in range(1024) if exp[i] != mdl[i]))

main()
