#!/usr/bin/env python3
"""rimpic: iOS's four rims (fixed_frag b20a27 and 80d4bb) drawn by our two programs (compiler/src/rimfrag.rs) beside iOS's own live ones, in one pass of 16 draws over noise.
usage: genrimpic.py table DIR     DIR/blocks.bin (16 x 512 bytes, buffer 1 of each draw), draws.txt, before.bgra (780x1740) and table.txt (how many pixels each mistake would change, by the model)
       genrimpic.py bar DIR       DIR/pred.txt, pred.sha256, README.txt and run.sh, when DIR has jobs/, ui_replay and COMMIT from their maker (platform/src/uiown.rs)
       genrimpic.py read DIR      the bar       genrimpic.py test DIR      the reader's test, with made-up results
14 draws have constants that iOS had (run1), two are made here: the outline's normal turned, other colours. Each shows two sides and a corner of its outline, another corner from draw to draw."""
import hashlib, os, pickle, shutil, struct, sys
import numpy as np
P = os.environ['PVRSP']; W, H = 780, 1740; CW, CH, GX, GY = 372, 200, 392, 216; f = np.float32; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); lit = lambda i: struct.unpack('<f', struct.pack('<I', i))[0]
JOBS = ('1-ours-one', '2-live', '3-ours')                                           # in the order they run
COMMON = {12: 'f0', 136: 'e1.0859375', 138: 'e0', 148: 'e0.92138671875', 150: 'e1.0859375', 208: 'e1', 212: 'e0', 214: 'e0', 216: 'e-1', 218: 'e1', 222: 'e0', 228: 'e.75', 230: 'e0', 244: 'e0'}


def table(o):
    os.makedirs(o, exist_ok=True); R = pickle.load(open(P + '/hybrid/vert/work/rims.pkl', 'rb')); has = {'b20a27': {}, '80d4bb': {}}
    for k, x, *_ in R:
        if x and all(x[b:b + (4 if v[0] == 'f' else 2)] == struct.pack('<' + v[0], float(v[1:])) for b, v in COMMON.items()): has[k][x[:272]] = has[k].get(x[:272], 0) + 1
    draws, blocks = [], b''; rnd = np.random.RandomState(20261224)
    for n, k in enumerate(('b20a27', '80d4bb')):
        # by how often iOS had them, but each with another outline or other colours than those before
        L, seen = [], set()
        for x, c in sorted(has[k].items(), key=lambda z: (-z[1], z[0])):
            key = (x[:8], x[32:44], x[248:264]); 
            if key not in seen and min(struct.unpack('<2f', x[:8])) >= 15: seen.add(key); L.append(x)
        L = L[:7]; x = bytearray(L[0]); a = .6 + n; struct.pack_into('<4f', x, 16, np.cos(a), -np.sin(a), np.sin(a), np.cos(a)); struct.pack_into('<4e', x, 248, .9, .4, .2, .8); struct.pack_into('<4e', x, 256, .1, .5, .6, .6); struct.pack_into('<e', x, 210, -.4); struct.pack_into('<e', x, 220, .3)
        if n: struct.pack_into('<3f', x, 32, 1., .25, 40.)
        for i, x in enumerate(L + [bytes(x)]):
            j = 2 * i + n; X, Y = 4 + GX * (j % 2), 6 + GY * (j // 2); hx, hy = struct.unpack('<2f', x[:8]); sx, sy = (1, 1), (-1, 1); sx, sy = ((1, 1), (-1, 1), (1, -1), (-1, -1))[i % 4]
            # half a unit a pixel, as iOS draws them; the outline's corner 9 units inside the cell's own corner
            w, h = CW / 2, CH / 2; u = (hx + 9 - w, hx + 9) if sx > 0 else (-hx - 9, -hx - 9 + w); v = (hy + 9 - h, hy + 9) if sy > 0 else (-hy - 9, -hy - 9 + h)
            draws.append(('box' if n == 0 else 'corner', X, Y, CW, CH, *(struct.pack('>f', z).hex() for z in (u[0], v[0], u[1], v[1])), len(blocks) // 512)); blocks += bytes(x) + bytes(512 - 272)
    order = sorted(range(16), key=lambda i: draws[i][-1] % 8 * 2 + draws[i][-1] // 8); open(o + '/draws.txt', 'w').write(''.join(' '.join(map(str, draws[i])) + '\n' for i in order)); open(o + '/blocks.bin', 'wb').write(blocks)
    # the picture below: every value of a colour, opaque on the left of each cell, with less alpha on the right, never more colour than alpha
    b = rnd.randint(0, 256, (H, W, 4)); a = np.where((np.arange(W) - 4) % GX < CW * 2 // 3, 255, b[..., 3]); b[..., :3] = np.where(a[..., None] == 255, b[..., :3], b[..., :3] * a[..., None] // 255); b[..., 3] = a; open(o + '/before.bgra', 'wb').write(b.astype(np.uint8).tobytes())
    D = load(o); base = model(o, D); say = ['draws %d: %d of a box, %d of a corner; pixels %d' % (len(D), sum(d[0] == 'box' for d in D), sum(d[0] == 'corner' for d in D), len(D) * CW * CH)]
    inside = np.zeros((H, W), bool); 
    for d in D: inside[d[2]:d[2] + d[4], d[1]:d[1] + d[3]] = True
    say.append('pixels that the draws change: %d; where every rim is under .0001: %d, and of those the model changes %d' % ((base[0] != b).any(-1).sum(), base[1].sum(), ((base[0] != b).any(-1) & base[1]).sum()))
    for what, k in (('colours A and B exchanged', dict(swap=1)), ('lights exchanged', dict(light=-1)), ('the pressing of rims 3 and 4 left out', dict(press=0)), ('the corner as a box', dict(box=1)), ('the matrix not rounded to halves', dict(rounds=0)), ('x and y exchanged in the normal', dict(turn=1)), ('the soft share .75 as 1', dict(soft=1.)), ('the limit left out', dict(lim=9.)), ('the last scale left out', dict(s148=1.))):
        m = model(o, D, **k)[0]; x = np.abs(m.astype(int) - base[0].astype(int)).max(-1); say.append('%7d of %d pixels change, by up to %3d, if: %s' % ((x > 0).sum(), inside.sum(), x.max(), what))
    open(o + '/table.txt', 'w').write('\n'.join(say) + '\n'); print('\n'.join(say))


def load(o): return [(l[0], *map(int, l[1:5]), *(struct.unpack('>f', bytes.fromhex(z))[0] for z in l[5:9]), int(l[9])) for l in (x.split() for x in open(o + '/draws.txt'))]


def model(o, D, swap=0, light=1, press=1, box=0, rounds=1, turn=0, soft=None, lim=None, s148=None, only=None):
    """iOS's module on every pixel, in doubles but for the halves its live programs have -> (the picture, where all rims together are under .0001)"""
    B = open(o + '/blocks.bin', 'rb').read(); out = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4).copy(); none = np.zeros((H, W), bool); h = (lambda x: np.asarray(x).astype(np.float16).astype(np.float64)); hm = h if rounds else (lambda x: x); sat = lambda x: np.clip(x, 0, 1)
    with np.errstate(all='ignore'):
        for n, (kind, X, Y, w, hh, u0, v0, u1, v1, k) in enumerate(D):
            if only is not None and n != only: continue
            x = B[512 * k:512 * k + 272]; U = struct.unpack('<12f', x[:48]); C = struct.unpack('<32e', x[208:272]); M = np.array(struct.unpack('<20e', x[96:136]), float).reshape(5, 4); L, _ = struct.unpack('<2e', x[136:140]); L = lim or L; sa, sb = struct.unpack('<2e', x[148:152]); sa = s148 or sa
            px, py = np.meshgrid(u0 + (u1 - u0) * (np.arange(w) + .5) / w, v0 + (v1 - v0) * (np.arange(hh) + .5) / hh); ax, ay = np.abs(px), np.abs(py); hx, hy = U[:2]
            if kind == 'box' or box: qx, qy = h(ax - hx), h(ay - hy); d = np.maximum(qx, qy); g = qx > qy; nx, ny = np.where(g, 1., 0.), np.where(g, 0., 1.)
            else:
                r = abs(U[10]); e = r * lit(0x3FC3AB4B); q = e + (r - e) * max(U[8], U[9]); qx, qy = ax - hx + q, ay - hy + q; tx, ty = np.maximum(0, (ax - hx + e) / e), np.maximum(0, (ay - hy + e) / e); l = np.hypot(tx, ty); hi, lo = np.maximum(tx, ty), np.minimum(tx, ty); t = np.where(hi == 0, 0, sat(lo / hi))
                p = (((lit(0x4049FC11) - t * lit(0x3F6D11E0)) * t + lit(0xC06909C0)) * t + lit(0x3FA24ECF)) * t + lit(0x3E897CE5); far = l + 1 - 1 / (1 - t * t * sat(l) * p); near = np.hypot(np.maximum(0, tx * lit(0x3FC3AB4B) + lit(0xBF075697)), np.maximum(0, ty * lit(0x3FC3AB4B) + lit(0xBF075697))) * lit(0x3F277765) + lit(0x3EB11136)
                a, b = far + (near - far) * U[8], far + (near - far) * U[9]; g = np.where(ty > tx, 1., -1.); D_ = a + (b - a) * sat(.5 - g + g * t) - 1; zx, zy = np.maximum(0, qx), np.maximum(0, qy); l = np.hypot(zx, zy); ux, uy = np.where(l > 0, zx / l, 0), np.where(l > 0, zy / l, 0); on = ux + uy > 0; s = qx > qy
                nx, ny = np.where(on, ux, np.where(s, 1., 0.)), np.where(on, uy, np.where(s, 0., 1.)); d = np.minimum(h(np.maximum(qx, qy)), 0) + e * D_
            nx, ny = nx * np.where(px >= 0, 1, -1), ny * np.where(py >= 0, 1, -1)
            if turn: nx, ny = ny, nx
            Nx, Ny = U[4] * nx + U[5] * ny, U[6] * nx + U[7] * ny; Ny = Ny / np.hypot(Nx, Ny); dot = -Ny * light; Z = -d; st = np.zeros_like(Z)
            # the differences inside each two by two pixels, by their place on the screen
            for ax_, off in ((1, X & 1), (0, Y & 1)):
                z = np.moveaxis(Z, ax_, 0); i = np.arange(z.shape[0]); a = (i + off) // 2 * 2 - off; b = a + 1; ok = (a >= 0) & (b < z.shape[0]); g = np.zeros_like(z); g[ok] = np.abs(z[b[ok]] - z[a[ok]]); st += np.moveaxis(g, 0, ax_)
            fw = np.maximum(st, 1e-4); S = C[10] if soft is None else soft; e0 = sat(Z / fw + .5)
            def rim(wd, th, sf, sg): q = sat(Z / wd); c = 1 - q if sf is None else np.where(q < 1, 1., 0.) * (1 - sf) + (1 - q) * sf; return e0 * c * sat((wd - Z) / fw + .5) * sat((sg * dot - th) / max(1 - th, 1e-4))
            r = [rim(C[0], C[1], S, 1), rim(C[5], C[6], S, -1), rim(C[12], C[13], None, 1), rim(C[15], C[16], None, -1)]; none[Y:Y + hh, X:X + w] = sum(r) < 1e-4
            if press: r[2], r[3] = r[2] / np.maximum(C[14] + 1 - C[14] * r[2], 1e-4), r[3] / np.maximum(C[17] + 1 - C[17] * r[3], 1e-4)
            A, Bb = (C[27], C[23]) if swap else (C[23], C[27]); T = (r[2] + r[0]) * A + (r[3] + r[1]) * Bb; c = out[Y:Y + hh, X:X + w][..., [2, 1, 0, 3]] / 255.; e = c[..., :3] * sb; al = c[..., 3]; i = e / np.maximum(al, 1e-4)[..., None]
            o4 = hm(hm(hm(i[..., :1] * M[0]) + hm(i[..., 1:2] * M[1]) + hm(i[..., 2:3] * M[2])) + hm(al[..., None] * M[3]) + M[4]); oa = sat(o4[..., 3]); rgb = o4[..., :3] * (oa * T)[..., None]; oa = oa * T; rgb = np.clip(rgb / np.maximum(oa, 1e-4)[..., None], -.75, L) * oa[..., None]
            z = np.concatenate([sa * (rgb + (1 - oa)[..., None] * e), ((1 - oa) * al + oa)[..., None]], -1); z = np.clip(h(z), 0, 1); out[Y:Y + hh, X:X + w] = np.floor(z * 255 + .5).astype(np.uint8)[..., [2, 1, 0, 3]]
    return out, none


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(table=table)
    if len(A) != 2 or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1])))
