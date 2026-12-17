#!/usr/bin/env python3
"""Test picture, CPU reference and per-pixel check for Smelt's own present pass (INTEGRATION-NOTES.md, section 3d).

The present pass (our version, written for Smelt, same result as the host's): one quad over the target, one 2D
sample with normalized coordinates, clamp to edge, linear min/mag filter, no mipmaps, written as is (no blending)
into an RGBA8Unorm target.

usage:
  present_ref.py picture SW SH OUT.raw            unsymmetric RGBA8 test picture (source texture), SW x SH, row = SW*4
  present_ref.py expect SW SH TW TH SRC.raw OUT.raw   CPU reference of the pass into TW x TH (quad = whole target,
                                                    texcoords (0,0) top-left .. (1,1) bottom-right)
  present_ref.py check TW TH EXPECT.raw GOT.raw [--tol N] [--pitch BYTES]
                                                    every pixel; prints counts, first 8 misses; exit 0 PASS, 1 FAIL
  present_ref.py selftest

Picture: R = x ramp, G = y ramp, B = a checker whose period differs in x and y, A = 255 except a 1-pixel border of
A = 0x80 on the top row and left column only. No mirror or turn of it equals itself (selftest checks this),
so a flip, a turn, a swapped R/B (BGRA) or an off-by-one row shows.
Filter model [guess, to be measured]: texel centres at (i + 0.5), u = x_t * SW / TW - 0.5 for target pixel centre
x_t = x + 0.5, weights in full precision, result rounded to nearest; the GPU filters with fewer weight bits, so
scaled runs use --tol 2 (1:1 runs sample texel centres exactly and must match with --tol 0).
"""
import struct, sys


def picture(sw, sh):
    out = bytearray(sw * sh * 4)
    for y in range(sh):
        for x in range(sw):
            r = (x * 255) // max(sw - 1, 1)
            g = (y * 255) // max(sh - 1, 1)
            b = 0xe0 if ((x // 7) + (y // 3)) & 1 else 0x20
            a = 0x80 if (y == 0 or x == 0) else 0xff
            out[(y * sw + x) * 4:(y * sw + x) * 4 + 4] = bytes((r, g, b, a))
    return out


def expect(sw, sh, tw, th, src):
    def tex(i, j, c):
        i = min(max(i, 0), sw - 1); j = min(max(j, 0), sh - 1)
        return src[(j * sw + i) * 4 + c]
    out = bytearray(tw * th * 4)
    for y in range(th):
        v = (y + 0.5) * sh / th - 0.5; j0 = int(v // 1); fy = v - j0
        for x in range(tw):
            u = (x + 0.5) * sw / tw - 0.5; i0 = int(u // 1); fx = u - i0
            for c in range(4):
                val = (tex(i0, j0, c) * (1 - fx) * (1 - fy) + tex(i0 + 1, j0, c) * fx * (1 - fy)
                       + tex(i0, j0 + 1, c) * (1 - fx) * fy + tex(i0 + 1, j0 + 1, c) * fx * fy)
                out[(y * tw + x) * 4 + c] = min(255, max(0, int(val + 0.5)))
    return out


def check(tw, th, exp, got, tol=0, pitch=None):
    pitch = pitch or tw * 4
    bad, first = 0, []
    for y in range(th):
        for x in range(tw):
            e = exp[(y * tw + x) * 4:(y * tw + x) * 4 + 4]; g = got[y * pitch + x * 4:y * pitch + x * 4 + 4]
            if len(g) < 4 or any(abs(a - b) > tol for a, b in zip(e, g)):
                bad += 1
                if len(first) < 8: first.append((x, y, bytes(e).hex(), bytes(g).hex()))
    return bad, first


def selftest():
    p = picture(13, 9)
    rows = [bytes(p[y * 52:(y + 1) * 52]) for y in range(9)]
    flip_v = b''.join(reversed(rows))
    flip_h = b''.join(b''.join(r[i * 4:i * 4 + 4] for i in reversed(range(13))) for r in rows)
    swap = bytearray(p); swap[0::4], swap[2::4] = p[2::4], p[0::4]
    assert len({bytes(p), flip_v, flip_h, bytes(swap)}) == 4, 'picture is symmetric'
    assert expect(13, 9, 13, 9, p) == p, '1:1 must be an exact copy'
    s = expect(13, 9, 26, 18, p)
    assert check(26, 18, s, s)[0] == 0 and check(26, 18, s, bytes(len(s)))[0] > 0
    print('selftest PASS')


def main(a):
    if not a or a[0] == 'selftest': return selftest() or 0
    if a[0] == 'picture':
        sw, sh = int(a[1]), int(a[2]); open(a[3], 'wb').write(picture(sw, sh)); return 0
    if a[0] == 'expect':
        sw, sh, tw, th = map(int, a[1:5]); open(a[6], 'wb').write(expect(sw, sh, tw, th, open(a[5], 'rb').read())); return 0
    if a[0] == 'check':
        tw, th = int(a[1]), int(a[2]); tol = int(a[a.index('--tol') + 1]) if '--tol' in a else 0
        pitch = int(a[a.index('--pitch') + 1]) if '--pitch' in a else None
        bad, first = check(tw, th, open(a[3], 'rb').read(), open(a[4], 'rb').read(), tol, pitch)
        print('RESULT %s ok=%d bad=%d tol=%d' % ('PASS' if bad == 0 else 'FAIL', tw * th - bad, bad, tol))
        for f in first: print('  miss x=%d y=%d want %s got %s' % f)
        return 0 if bad == 0 else 1
    print(__doc__); return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
