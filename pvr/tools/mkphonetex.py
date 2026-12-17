#!/usr/bin/env python3
"""phone_tex inputs on the k03L base (rawtex --map): expected per-pixel pictures and our own texel set file.

usage: mkphonetex.py K03REP     (K03REP = mkk03.py output; writes vendor.map, own.set, own.map there)
k03L: full-target triangle, uv = pixel centre / 32, nearest, clamp: pixel (x, y) shows texel (x / 8, y / 8) of the 4x4
linear RGBA8 texture at 0x8000370000 (16-byte rows; image entry at 0xf000010020 unchanged).
Own texels: 16 distinct words, no two equal under a swap of U/V, a flip in U or V, or a wrong row pitch (checked here).
"""
import os, struct, sys
TEX = 0x8000370000

def tex_words(rep):
    B = open(os.path.join(rep, 'tri_va.bin'), 'rb').read(); o = 0
    while o < len(B):
        va, n, f = struct.unpack_from('<QQQ', B, o); o += 24
        if va <= TEX < va + n: return list(struct.unpack_from('<16I', B, o + TEX - va))
        o += n
    sys.exit('texture not in tri_va.bin')

def picture(t): return [t[(y // 8) * 4 + x // 8] for y in range(32) for x in range(32)]
def wmap(p, path): open(path, 'w').write('\n'.join(' '.join('%08x' % w for w in p[32 * y:32 * y + 32]) for y in range(32)) + '\n')

def main(rep):
    v = tex_words(rep)
    if len(set(v)) != 16: sys.exit('vendor texels not distinct')
    own = [0xff000000 | (0x11 * (i + 1)) << 16 | (0xf0 - 0x0f * i) << 8 | (0x30 + 0x09 * ((5 * i) % 16)) for i in range(16)]
    assert len(set(own)) == 16
    P = picture(own)
    for name, alt in [('swap uv', [own[(i % 4) * 4 + i // 4] for i in range(16)]), ('flip u', [own[(i // 4) * 4 + 3 - i % 4] for i in range(16)]),
                      ('flip v', [own[(3 - i // 4) * 4 + i % 4] for i in range(16)]), ('pitch 20', [own[(i * 5 // 4) % 16] for i in range(16)])]:
        assert picture(alt) != P, name
    wmap(picture(v), os.path.join(rep, 'vendor.map')); wmap(P, os.path.join(rep, 'own.map'))
    open(os.path.join(rep, 'own.set'), 'w').write('# own texels, 4x4 RGBA8 linear at 0x8000370000\n%x 10 %s %s\n' % (
        TEX, ' '.join('%x' % w for w in v), ' '.join('%x' % w for w in own)))
    print('vendor texels', ' '.join('%08x' % w for w in v)); print('own texels   ', ' '.join('%08x' % w for w in own))

if __name__ == '__main__': main(sys.argv[1])
