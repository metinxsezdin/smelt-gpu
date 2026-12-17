#!/usr/bin/env python3
"""Expected 32x32 RGBA8 picture of the own pair vp_hm + p_hm, second data set (job from our own parts) (computed before any run).
clip = M * pos (M column-major from the uniform buffer, w = 1), screen px = (ndc + 1) * 16 (y down as mkvary),
colour = noperspective barycentric mix of the half4 vertex colours, unorm8 round-half-up. Pixels whose centre is within
EDGE px of an edge are 'edge' (either clear or covered accepted); every other pixel is checked to TOL per byte."""
import json, struct, sys
M = [[0.75, -0.25, 0.0, 0.0], [0.3125, 0.875, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [-0.125, 0.0625, 0.0, 1.0]]  # columns
POS = [(0.625, -0.8125, 0.0, 1.0), (0.5, 0.75, 0.0, 1.0), (-0.875, 0.125, 0.0, 1.0)]
COL = [(0.0, 0.5, 1.0, 1.0), (1.0, 1.0, 0.25, 0.75), (0.5, 0.0, 0.125, 1.0)]   # exact in f16
CLEAR = 0xff400000; EDGE = 0.75; TOL = 2
def clip(p): return [sum(M[c][r] * p[c] for c in range(4)) for r in range(4)]
def scr(p):
    q = clip(p); return ((q[0] / q[3] + 1) * 16, (q[1] / q[3] + 1) * 16)
S = [scr(p) for p in POS]
def ef(a, b, x, y): return (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
area = ef(S[0], S[1], S[2][0], S[2][1])
def u8(x): return int(min(1.0, max(0.0, x)) * 255 + 0.5)
pix, kind = [], []
for py in range(32):
    for px in range(32):
        x, y = px + 0.5, py + 0.5
        w = [ef(S[1], S[2], x, y) / area, ef(S[2], S[0], x, y) / area, ef(S[0], S[1], x, y) / area]
        def seg(a, b):
            vx, vy = b[0] - a[0], b[1] - a[1]; t = max(0.0, min(1.0, ((x - a[0]) * vx + (y - a[1]) * vy) / (vx * vx + vy * vy)))
            return ((x - a[0] - t * vx) ** 2 + (y - a[1] - t * vy) ** 2) ** 0.5
        d = [seg(S[i], S[(i + 1) % 3]) for i in range(3)]
        inside = min(w) >= 0
        c = [sum(w[i] * COL[i][k] for i in range(3)) for k in range(4)]
        word = u8(c[0]) | u8(c[1]) << 8 | u8(c[2]) << 16 | u8(c[3]) << 24
        pix.append(word if inside else CLEAR)
        kind.append('E' if min(abs(v) for v in d) < EDGE else ('C' if inside else 'B'))
if __name__ == '__main__':
    out = sys.argv[1]
    json.dump(dict(M=M, POS=POS, COL=COL, screen=S, clear=CLEAR, tol=TOL, edge=EDGE, pix=pix, kind=''.join(kind)), open(out, 'w'))
    print('screen', [(round(a, 3), round(b, 3)) for a, b in S], 'covered', kind.count('C'), 'edge', kind.count('E'), 'clear', kind.count('B'))
    for py in range(0, 32, 2): print(''.join({'C': '#', 'E': '+', 'B': '.'}[kind[py*32+px]] for px in range(32)))
