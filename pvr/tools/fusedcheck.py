#!/usr/bin/env python3
"""Where our fused multiply-adds and iOS's separate multiply and add (as Vulkan runs them) give other bits: fixed_vert_lph_spc's matrix and scaled coordinates over
made-up inputs of the kinds iOS can send. Exact arithmetic, each result rounded to f32 once per instruction; no GPU. It says what to watch for on the phone, not what the GPU does.
Assumed, not measured: a corner is snapped to 1/256 pixel, a linear filter's weight has 8 bits, the group with three operands is really fused.
usage: fusedcheck.py [N]"""
import math, random, sys
from fractions import Fraction as F


def f32(x):
    if x == 0: return 0.0
    s, a = (-1 if x < 0 else 1), abs(F(x)); e = a.numerator.bit_length() - a.denominator.bit_length()
    if F(2) ** e > a: e -= 1
    q = F(2) ** max(e - 23, -149); n = a / q; k = n.numerator // n.denominator; r = n - k
    return s * float((k + (r > F(1, 2) or (r == F(1, 2) and k & 1))) * q)


mul = lambda a, b: f32(F(a) * F(b))
add = lambda a, b: f32(F(a) + F(b))
fma = lambda a, b, c: f32(F(a) * F(b) + F(c))
W, H = 780, 1740


def row(m, r, p):
    a = add(add(add(mul(m[4 + r], p[1]), mul(m[r], p[0])), mul(m[8 + r], p[2])), mul(m[12 + r], p[3]))
    g = mul(m[r], p[0])
    for c in (1, 2, 3): g = fma(m[4 * c + r], p[c], g)
    return a, g


def corners(n, matrix, point):
    bits = snap = 0; far = 0.0
    for _ in range(n):
        m, p = [f32(x) for x in matrix()], [f32(x) for x in point()]
        x, y = row(m, 0, p), row(m, 1, p)
        px = lambda v: (F(v) + 1) / 2 * W; py = lambda v: (1 - F(v)) / 2 * H
        bits += x[0] != x[1] or y[0] != y[1]
        far = max(far, float(abs(px(x[0]) - px(x[1]))), float(abs(py(y[0]) - py(y[1]))))
        snap += any(round(256 * f(v[0])) != round(256 * f(v[1])) for f, v in ((px, x), (py, y)))
    return bits, snap, far


def coords(n, scale, offset, value, size):
    bits = weight = 0; far = 0.0
    for _ in range(n):
        w = size(); s, o, u = f32(scale(w)), f32(offset(w)), f32(value(w))
        a, b = add(mul(s, u), o), fma(s, u, o)
        bits += a != b; far = max(far, float(abs(F(a) - F(b)) * w))
        weight += round(256 * (F(a) * w - F(1, 2))) != round(256 * (F(b) * w - F(1, 2)))
    return bits, weight, far


def main():
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 4000; R = random.Random(9); r = R.uniform
    ortho = lambda sx=1.0, sy=1.0, a=0.0, tx=0.0, ty=0.0: [2 / W * sx * math.cos(a), -2 / H * sx * math.sin(a), 0, 0, -2 / W * sy * math.sin(a), -2 / H * sy * math.cos(a), 0, 0, 0, 0, 1, 0, 2 / W * tx - 1, 1 - 2 / H * ty, 0, 1]
    whole = lambda: (R.randrange(W + 1), R.randrange(H + 1), 0, 1); part = lambda: (r(0, W), r(0, H), 0, 1)
    print('corners, %d each: other bits, another 1/256 pixel, the most in pixels' % n)
    for name, m, p in (('the screen, whole pixels', lambda: ortho(), whole), ('moved by whole pixels', lambda: ortho(tx=R.randrange(-W, W), ty=R.randrange(-H, H)), whole), ('scaled 0.5 to 1.2 and moved (opening an app)', lambda: (lambda s: ortho(s, s, 0, r(0, 200), r(0, 400)))(r(0.5, 1.2)), part),
                       ('turned by up to 3 degrees (icons that shake)', lambda: ortho(a=r(-0.05, 0.05), tx=r(0, W), ty=r(0, H)), lambda: (r(-60, 60), r(-60, 60), 0, 1)), ('turned by any angle', lambda: ortho(a=r(0, 6.283), tx=r(0, W), ty=r(0, H)), lambda: (r(-400, 400), r(-400, 400), 0, 1)),
                       ('perspective (w not 1)', lambda: (lambda m: m[:3] + [r(-1e-3, 1e-3)] + m[4:])(ortho(a=r(-0.5, 0.5), tx=r(0, W), ty=r(0, H))), lambda: (r(-400, 400), r(-400, 400), 0, 1))):
        print('  %-48s %5.1f %% %6.2f %%  %.1e' % ((name,) + (lambda b, s, f: (100 * b / n, 100 * s / n, f))(*corners(n, m, p))))
    print('coordinates, %d each: other bits, another 1/256 weight of a linear filter, the most in texels' % n)
    any_ = lambda: R.randrange(16, 2049); two = lambda: 2 ** R.randrange(5, 12)
    for name, s, o, u, w in (('texels to 0..1, no offset (every dumped draw)', lambda w: 1 / w, lambda w: 0, lambda w: R.randrange(w + 1), any_), ('the same with an offset of whole texels', lambda w: 1 / w, lambda w: R.randrange(w) / w, lambda w: R.randrange(w + 1), any_),
                             ('the same, the side a power of two', lambda w: 1 / w, lambda w: R.randrange(w) / w, lambda w: R.randrange(w + 1), two), ('0..1 into a part of an atlas', lambda w: R.randrange(1, w) / w, lambda w: R.randrange(w) / w, lambda w: R.randrange(2), any_),
                             ('a value between the corners', lambda w: R.randrange(1, w) / w, lambda w: R.randrange(w) / w, lambda w: r(0, 1), any_)):
        print('  %-48s %5.1f %% %6.2f %%  %.1e' % ((name,) + (lambda b, t, f: (100 * b / n, 100 * t / n, f))(*coords(n, s, o, u, w))))


if __name__ == '__main__':
    main()
