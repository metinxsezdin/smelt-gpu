#!/usr/bin/env python3
"""rimpic3: iOS's four rims (fixed_frag b20a27 and 80d4bb) drawn by our two programs (compiler/src/rimfrag.rs) beside iOS's own live ones: first the two rim draws of a pass that iOS had, as it was recorded, then 16 draws of a table; over noise.
rimpic and rimpic2 (2026-12-25) drew nothing, with our program and with iOS's: the maker had put the coordinates of a cell on a quad as large as the target, so that nothing of the rims was in sight. Their folders have their own copies of this script.
usage: genrimpic.py table DIR     DIR/blocks.bin (16 x 512 bytes, buffer 1 of each draw), draws.txt, recorded.bin and recorded.txt (the same of the recorded pass, a line for each quad), before.bgra (780x1740) and table.txt (how many pixels each mistake would change, by the model)
       genrimpic.py bar DIR       DIR/pred.txt, pred.sha256, README.txt and run.sh, when DIR has jobs/, ui_replay and COMMIT from their maker (platform/src/uiown.rs)
       genrimpic.py read DIR      the bar       genrimpic.py test DIR      the reader's test, with made-up results
14 draws have constants that iOS had (run1), two are made here: the outline's normal turned, other colours. iOS's scales go through them, the three pairs that were seen (SCALES). Each shows two sides and a corner of its outline, another corner from draw to draw."""
import hashlib, os, pickle, shutil, struct, sys
import numpy as np
P = os.environ['PVRSP']; W, H = 780, 1740; CW, CH, GX, GY = 372, 200, 392, 216; f = np.float32; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); lit = lambda i: struct.unpack('<f', struct.pack('<I', i))[0]
JOBS = ('1-live-recorded', '2-ours-recorded', '3-live', '4-ours'); FROM = '/hybrid/shadow1/out/step4c/smelt-ui/last/'                                           # in the order they run
COMMON = {12: 'f0', 136: 'e1.0859375', 138: 'e0', 148: 'e0.92138671875', 150: 'e1.0859375', 208: 'e1', 212: 'e0', 214: 'e0', 216: 'e-1', 218: 'e1', 222: 'e0', 228: 'e.75', 230: 'e0', 244: 'e0'}


# (halves at 148 and 150, the limit at 136): run1, every draw; step3, a drawn one; the pair that lies in step3's memory, with the two limits that go with such a scale there or by its size
SCALES = [(0x3b5f, 0x3c58, 0x3c58), (0x3b5e, 0x3c58, 0x3c58), (0x3a6a, 0x3cfd, 0x3cfd), (0x3a6a, 0x3cfd, 0x3c00), (0x3b5e, 0x3c58, 0x3c00)]


def returns(x):
    """rimfrag::returns, for a draw's constants"""
    l, = struct.unpack('<e', x[136:138]); a, b = struct.unpack('<2e', x[148:152]); return 0 < l <= 2 and 0 < a <= 1 and 1 <= b <= 4 and abs(a * b - 1) * 255 <= .3


def share():
    """how many of run1's draws of the two pipelines keep every condition: counted on their recorded constants"""
    R = pickle.load(open(P + '/hybrid/vert/work/rims.pkl', 'rb')); n = [0, 0, 0]
    for _, x, *_ in R: n[2 if x is None else 0 if all(x[b:b + (4 if v[0] == 'f' else 2)] == struct.pack('<' + v[0], float(v[1:])) for b, v in COMMON.items() if b not in (136, 148, 150, 214)) and x[214:216] in (b'\0\0', b'\0\x80') and returns(x) else 1] += 1
    return 'draws of the two pipelines in run1: %d; %d keep every condition of our programs, %d do not, %d have no constants in the recording' % (len(R), *n)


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
            x = bytearray(x); a, b_, l = SCALES[i % 5]; struct.pack_into('<2H', x, 148, a, b_); struct.pack_into('<H', x, 136, l)
            if i == 3: struct.pack_into('<H', x, 214, 0x8000)
            assert returns(x); j = 2 * i + n; X, Y = 4 + GX * (j % 2), 6 + GY * (j // 2); hx, hy = struct.unpack('<2f', x[:8]); sx, sy = (1, 1), (-1, 1); sx, sy = ((1, 1), (-1, 1), (1, -1), (-1, -1))[i % 4]
            # half a unit a pixel, as iOS draws them; the outline's corner 9 units inside the cell's own corner
            w, h = CW / 2, CH / 2; u = (hx + 9 - w, hx + 9) if sx > 0 else (-hx - 9, -hx - 9 + w); v = (hy + 9 - h, hy + 9) if sy > 0 else (-hy - 9, -hy - 9 + h)
            draws.append(('box' if n == 0 else 'corner', X, Y, CW, CH, *(struct.pack('>f', z).hex() for z in (u[0], v[0], u[1], v[1])), len(blocks) // 512)); blocks += bytes(x) + bytes(512 - 272)
    order = sorted(range(16), key=lambda i: draws[i][-1] % 8 * 2 + draws[i][-1] // 8); open(o + '/draws.txt', 'w').write(''.join(' '.join(map(str, draws[i])) + '\n' for i in order)); open(o + '/blocks.bin', 'wb').write(blocks)
    # the picture below: every value of a colour, opaque on the left of each cell, with less alpha on the right, never more colour than alpha
    b = rnd.randint(0, 256, (H, W, 4)); a = np.where((np.arange(W) - 4) % GX < CW * 2 // 3, 255, b[..., 3]); b[..., :3] = np.where(a[..., None] == 255, b[..., :3], b[..., :3] * a[..., None] // 255); b[..., 3] = a; open(o + '/before.bgra', 'wb').write(b.astype(np.uint8).tobytes())
    recorded(o); z = pass_model(o); D = load(o); base = model(o, D); say = ['the recorded pass: %d quads in sight, %d pixels; the model changes %d of them' % (len(R := load(o, '/recorded.txt')), sum(d[3] * d[4] for d in R), (z != b).any(-1).sum()), share(), 'scales (148, 150) and limit (136) of the draws: ' + ', '.join('%.4f %.4f %.4f in %d' % (*[struct.unpack('<e', struct.pack('<H', z))[0] for z in q], sum(i % 5 == k for i in range(8)) * 2) for k, q in enumerate(SCALES)), 'draws %d: %d of a box, %d of a corner; pixels %d' % (len(D), sum(d[0] == 'box' for d in D), sum(d[0] == 'corner' for d in D), len(D) * CW * CH)]
    inside = np.zeros((H, W), bool); 
    for d in D: inside[d[2]:d[2] + d[4], d[1]:d[1] + d[3]] = True
    say.append('pixels that the draws change: %d; where every rim is under .0001: %d, and of those the model changes %d' % ((base[0] != b).any(-1).sum(), base[1].sum(), ((base[0] != b).any(-1) & base[1]).sum()))
    for what, k in (('colours A and B exchanged', dict(swap=1)), ('lights exchanged', dict(light=-1)), ('the pressing of rims 3 and 4 left out', dict(press=0)), ('the corner as a box', dict(box=1)), ('the matrix not rounded to halves', dict(rounds=0)), ('x and y exchanged in the normal', dict(turn=1)), ('the soft share .75 as 1', dict(soft=1.)), ('the limit left out', dict(lim=9.)), ('the last scale left out', dict(s148=1.)), ("run1's scales in every draw", dict(run1=1))):
        m = model(o, D, **k)[0]; x = np.abs(m.astype(int) - base[0].astype(int)).max(-1); say.append('%7d of %d pixels change, by up to %3d, if: %s' % ((x > 0).sum(), inside.sum(), x.max(), what))
    open(o + '/table.txt', 'w').write('\n'.join(say) + '\n'); print('\n'.join(say))


def load(o, f='/draws.txt'): return [(l[0], *map(int, l[1:5]), *(struct.unpack('>f', bytes.fromhex(z))[0] for z in l[5:9]), int(l[9])) for l in (x.split() for x in open(o + f))]


def recorded(o):
    """the two rim draws of the recorded pass, out of its own memory: recorded.bin (two blocks of 512 bytes) and recorded.txt, a line for each quad: kind, its pixels, the coordinates at their borders, which block"""
    import re
    s = open(P + FROM + 'pass.txt').read(); b = open(P + FROM + 'tri_va.bin', 'rb').read(); i = 0; M = []; hexed = lambda x: struct.pack('>f', x).hex()
    while i + 24 <= len(b): va, n, _ = struct.unpack_from('<3Q', b, i); M.append((va, b[i + 24:i + 24 + n])); i += 24 + n
    at = lambda a, n: next((m[a - va:a - va + n] for va, m in M if va <= a and a + n <= va + len(m)), None); lines, blocks = '', b''; ds = s.split('\n    Draw {')[-2:]; got = []
    for d in ds:
        q = {(a, int(n)): (int(k), int(x)) for a, n, k, x in re.findall(r'(Vertex|Fragment),\s*(\d+),\s*\): Bind \{\s*buffer: (\d+),\s*offset: (\d+)', d)}; ix = re.search(r'index: Some\(\s*\(\s*Bind \{\s*buffer: (\d+),\s*offset: (\d+)', d); got.append((q, int(ix[2]), int(re.search(r'count: (\d+)', d)[1]), [int(x) for x in re.search(r'scissor: Rect \{\s*x: (\d+),\s*y: (\d+),\s*w: (\d+),\s*h: (\d+)', d).groups()]))
    # where the buffer lies: the matrix of the target's pixels, the unit scale and both draws' lights must all be there
    M2 = struct.pack('<16f', 2 / 780, 0, 0, 0, 0, -2 / 1740, 0, 0, 0, 0, 0, 0, -1, 1, 0, 1); bases = []
    for va, m in M:
        k = m.find(M2)
        while k >= 0:
            a = va + k - got[0][0]['Vertex', 2][1]
            if all((z := at(a + g[0]['Fragment', 1][1], 272)) and z[214:218] == b'\0\0\0\xbc' and at(a + g[0]['Vertex', 2][1], 64) == M2 and at(a + g[0]['Vertex', 3][1], 16) == struct.pack('<4f', 1, 1, 0, 0) for g in got): bases.append(a)
            k = m.find(M2, k + 1)
    what = {tuple((at(a + g[0]['Fragment', 1][1], 272), at(a + g[0]['Vertex', 1][1], 768), at(a + g[1], 48)) for g in got) for a in bases}
    if len(what) != 1: raise SystemExit('the recorded pass: %d readings of its buffer' % len(what))
    for n, ((x, V, I), g) in enumerate(zip(what.pop(), got)):
        blocks += x + bytes(512 - 272); assert returns(x); kind = 'corner' if struct.unpack_from('<f', x, 40)[0] != 0 and n == 0 else 'box'; I = struct.unpack('<24H', I); sx, sy, sw, sh = g[3]; vert = lambda j: struct.unpack_from('<6f', V, 48 * j)
        for q in range(4):
            c = [vert(j) for j in I[6 * q:6 * q + 6]]; x0, x1, y0, y1 = min(v[0] for v in c), max(v[0] for v in c), min(v[1] for v in c), max(v[1] for v in c); u = {v[0]: v[4] for v in c}; w = {v[1]: v[5] for v in c}; assert all(u[v[0]] == v[4] and w[v[1]] == v[5] for v in c)
            # its pixels, by their middles, and no more than the scissor and the target let through
            X0, X1, Y0, Y1 = max(int(np.ceil(x0 - .5)), sx, 0), min(int(np.ceil(x1 - .5)), sx + sw, W), max(int(np.ceil(y0 - .5)), sy, 0), min(int(np.ceil(y1 - .5)), sy + sh, H)
            if X0 >= X1 or Y0 >= Y1: continue
            U = lambda z: u[x0] + (u[x1] - u[x0]) * (z - x0) / (x1 - x0); Q = lambda z: w[y0] + (w[y1] - w[y0]) * (z - y0) / (y1 - y0); lines += ' '.join(map(str, (kind, X0, Y0, X1 - X0, Y1 - Y0, *map(hexed, (U(X0), Q(Y0), U(X1), Q(Y1))), n))) + '\n'
    open(o + '/recorded.bin', 'wb').write(blocks); open(o + '/recorded.txt', 'w').write(lines)


def pass_model(o, L=None, **k):
    """the recorded pass's two draws by the model: each quad with a pixel more on every side, for the differences at its borders, and then its own pixels alone"""
    out = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4).copy(); D = L or load(o, '/recorded.txt')
    for kind, X, Y, w, h, u0, v0, u1, v1, n in D:
        a, b = (u1 - u0) / w, (v1 - v0) / h; l, t, r, d = (2 if X > 1 else 0), (2 if Y > 1 else 0), (2 if X + w < W - 1 else 0), (2 if Y + h < H - 1 else 0)
        out[Y:Y + h, X:X + w] = model(o, [(kind, X - l, Y - t, w + l + r, h + t + d, u0 - a * l, v0 - b * t, u1 + a * r, v1 + b * d, n)], blocks='/recorded.bin', **k)[0][Y:Y + h, X:X + w]
    return out


def model(o, D, blocks='/blocks.bin', swap=0, light=1, press=1, box=0, rounds=1, turn=0, soft=None, lim=None, s148=None, only=None, run1=0):
    """iOS's module on every pixel, in doubles but for the halves its live programs have -> (the picture, where all rims together are under .0001)"""
    B = open(o + blocks, 'rb').read(); out = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4).copy(); none = np.zeros((H, W), bool); h = (lambda x: np.asarray(x).astype(np.float16).astype(np.float64)); hm = h if rounds else (lambda x: x); sat = lambda x: np.clip(x, 0, 1)
    with np.errstate(all='ignore'):
        for n, (kind, X, Y, w, hh, u0, v0, u1, v1, k) in enumerate(D):
            if only is not None and n != only: continue
            x = B[512 * k:512 * k + 272]; U = struct.unpack('<12f', x[:48]); C = struct.unpack('<32e', x[208:272]); M = np.array(struct.unpack('<20e', x[96:136]), float).reshape(5, 4); L, _ = struct.unpack('<2e', x[136:140]); L = lim or L; sa, sb = struct.unpack('<2e', x[148:152]); sa = s148 or sa; sa, sb = (.92138671875, 1.0859375) if run1 else (sa, sb)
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


PRED = """Frozen before the run. What is asked: do OUR two programs of iOS's rims (compiler/src/rimfrag.rs) draw what iOS's OWN live programs (b20a27 and 80d4bb) draw, for draws whose constants keep the conditions of rimfrag::conditions and rimfrag::returns?
WHAT HAPPENED BEFORE: rimpic and rimpic2, 2026-12-25. One draw of the table drew nothing, with our program and then with iOS's own. The cause is in the jobs: the maker put the coordinates of a cell of 372x200 on a quad as large as the target. With the
  coordinates that those jobs really have the model says 0 pixels as well. So neither run says anything about our programs or about the state they stand in. Now the quad ends where its cell does, as iOS's do, and a second reader took the coordinates out of
  the finished jobs' memory and gave them to the model.
WHAT THE PROGRAMS ARE: the vendor's compile of our own shader (caprims3 b_s and c_s, iOS's calculation by its frozen bar), with the constants in other registers. iOS's programs DISCARD a pixel where the rims add up to under .0001, ours write the picture's
  own value there, times the draw's two scales: on paper the same 8-bit value for every pair our condition takes. Reciprocals of constants are made by the CPU, exactly rounded, where iOS's program asks the GPU: the last bit may differ.
THE STATE: iOS's two pipelines have 042e0f00 in item 1 of the state and the group 800041dc in their programs; ours have no such group and stand in 022e0f00. That word is the vendor's own for just these two programs (caprims3, there with a vertex program of
  ours); behind iOS's vertex program it is sent with them for the first time. What the one bit between the two words does is not decoded.
FOUR SUBMITS OF OURS, in this order, each once, each in a process of its own (ui_replay --draws, which loads the noise of before.bgra):
  1-live-recorded   a pass that iOS had (step4c, submit 569; it came out EQUAL on 2026-12-24 or before), its job AS IT WAS RECORDED, but only its last two draws, the rims.   REFERENCE if the fence came in time, it changed pixels and none
                    outside of the two draws' own. How near the model is, is reported and decides nothing: the job is iOS's own, so there is no layout to doubt. If it changes NOTHING, the run ends, and the fault is not in the table.
  2-ours-recorded   the same two draws with our two programs, a job of these two alone.   GOES ON if the fence came in time, it changed something, and no pixel is more than 1 step from 1-live-recorded's.
  3-live            iOS's programs, the 16 draws of the table.       REFERENCE under the conditions of the first, and each of the 16 changes pixels; and, as a guard against another wrong layout, of the pixels
                    the model changes at least 80 %% are within 2 steps of it, and no more than 1 %% of the others are more than 1 step from what they were.
  4-ours            our programs, the same 16 draws.                 PASSED: every one of the 1,357,200 pixels is 3-live's, bit for bit, and every one of 2-ours-recorded is 1-live-recorded's.
PROVEN for these draws only if 4-ours PASSED. The first that is not as it must be ends the run; so does a late or bad fence, a hang, a reboot, a lost phone. Nothing is run a second time.
If 1 changes pixels and 2 none, something holds our pixels back, the state or the program. If 2 changes others, the program or what it is given is not iOS's. If 4-ours differs, that is the result: how many pixels, by how much, and whether they lie where iOS
discards.
THE TABLE: 16 draws of 372x200 pixels that do not touch, 8 along a box and 8 along a corner. 14 have constants iOS had in run1 but for the scales and the limit, which are put in from the pairs seen (below); two are made here (the normal turned, other
colours). No depth, no stencil.

HOW SHARP IT IS, by the model (which no picture has confirmed yet):
%(table)s
WHAT THE JOBS ARE: the first is the recorded one, byte for byte. The others are by the maker in platform/src/uiown.rs (%(commit)s), the table's pipelines from the phone's own cache; each went through every check a job of ours passes before a kick, and was
read back: each draw starts the program it should (by its sum).
%(state)s
EXPECTED: all four as they should be; perhaps a few pixels one step off, for the reciprocals. Then it is NOT PASSED.

WHAT IS RUN:
%(files)s
The reader that decides is genrimpic.py in this folder.
"""
README = """rimpic3: iOS's four rims (fixed_frag b20a27 and 80d4bb, 1.46 and 1.47 %% of the fragment binds) by OUR programs beside iOS's live ones. NOT run. The bar is pred.txt; read it first.
Written by pvr/sh/genrimpic.py; the jobs by the maker in platform/src/uiown.rs (%(commit)s). It follows rimpic and rimpic2, whose quads were wrong.
WHAT IT SUBMITS: FOUR GPU SUBMITS OF OURS by our own driver, none by the vendor's, each in a process of its own through ui_replay --draws, iOS off, no retry:
  1-live-recorded   the two rim draws of a pass that iOS had, its job as recorded, iOS's own programs.
  2-ours-recorded   the same two draws with our programs.
  3-live            16 draws of a table with iOS's own programs: the reference.
  4-ours            the same 16 draws with ours.
TIME LIMITS: a fence later than 5 ms after the kick, or later than 20 ms with the kick itself, counts as a hang; the program waits for it 1 s at most, and the process has 20 s. run.sh ends at the first late or bad fence, at any exit of the kicker but 0, and at the first picture that is not as
the bar says. About 40 seconds in all.
IT NEEDS THE USER'S YES before it runs. run.sh looks for a dark screen before each job (hybrid/sources/dark.sh). Recordings and iOS's programs are in the jobs: this folder never goes into git.
RUN (coordinator only, iOS off, the phone LOCKED):  sh $PVRSP/rimpic3/run.sh     it takes the phone's lock itself, moves PHONE-STOP aside and back.
THE BAR, any time after:  python3 $PVRSP/rimpic3/genrimpic.py read $PVRSP/rimpic3
"""


def bar(o):
    if os.path.exists(o + '/out'): raise SystemExit(o + '/out exists: already run')
    D = load(o); r = open(P + '/blurpic/run.sh').read(); x = 'one 2-live-noise && one 1-ours-recorded && one 3-ours-noise && echo "ALL THREE"'
    for a, c in ((x, 'one 1-live-recorded 5..7 && one 2-ours-recorded 0..2 && one 3-live 0..16 && one 4-ours 0..16 && echo "ALL FOUR"'), ('$D/genblurpic.py read', '$D/genrimpic.py read'), ('D=$PVRSP/blurpic;', 'D=$PVRSP/rimpic3;'), ('(PASSED|REFERENCE)', '(PASSED|REFERENCE|GOES ON)'), ('# run.sh: blurpic once', '# run.sh: rimpic3 once'), ('one() { # JOB', 'one() { # JOB DRAWS'), ('$O/$1 $D/jobs/$1 >', '$O/$1 $D/jobs/$1 --draws $2 >')):
        if r.count(a) != 1: raise SystemExit('run.sh: ' + a)
        r = r.replace(a, c)
    open(o + '/run.sh', 'w').write(r); r = r.replace('three submits of ours', 'four submits of ours'); open(o + '/run.sh', 'w').write(r); shutil.copy2(os.path.abspath(__file__), o); commit = open(o + '/COMMIT').read().strip(); st = open(o + '/STATE.txt').read().strip()
    out = [P + x for x in ('/ios3pm/pm4/tri.cmd', '/ios3pm/pm4/tri_va.bin', '/hybrid/sources/dark.sh')]; names = out + sorted(os.path.join(a, x) for a, _, l in os.walk(o) for x in l if x not in ('pred.txt', 'pred.sha256', 'README.txt') and '__pycache__' not in a and 'jobs-old' not in a); open(o + '/README.txt', 'w').write(README % {'commit': commit})
    open(o + '/pred.txt', 'w').write(PRED % {'table': ''.join('  ' + l for l in open(o + '/table.txt')).rstrip('\n'), 'commit': commit, 'state': '\n'.join('  ' + l for l in st.split('\n')), 'files': '\n'.join('%s  %s' % (sha(x), os.path.relpath(x, o)) for x in names)}); open(o + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(o + '/pred.txt')); print(open(o + '/pred.sha256').read().strip())


def read(o):
    if open(o + '/pred.sha256').read().split()[0] != sha(o + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); got = {}; table, seen = load(o), load(o, '/recorded.txt')
    for j in JOBS:
        p = '%s/out/%s/' % (o, j)
        if not os.path.exists(p + 'picture.bgra'): print('%s: %s' % (j, 'NO PICTURE' if os.path.exists(p + 'log.txt') else 'not run')); return 1
        a = np.frombuffer(open(p + 'picture.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); got[j] = a; fence = 'RESULT fence Signalled' in open(p + 'log.txt').read(); changed = int((a != before).any(-1).sum()); far = lambda b: np.abs(a.astype(int) - b.astype(int)).max(-1)
        if 'live' in j:
            m, D = (pass_model(o), seen) if j == JOBS[0] else (model(o, table)[0], table); must = (m != before).any(-1); near = far(m); cells = np.zeros((H, W), bool)
            for d in D: cells[d[2]:d[2] + d[4], d[1]:d[1] + d[3]] = True
            out = int((a != before).any(-1)[~cells].sum()); stray = int((near[cells & ~must] > 1).sum()); one_off = int((near[cells & ~must] == 1).sum()); share = (near[must] <= 2).mean(); each = [int((a != before).any(-1)[d[2]:d[2] + d[4], d[1]:d[1] + d[3]].sum()) for d in D]; ok = bool(fence and changed and out == 0 and (j == JOBS[0] or min(each) > 0 and stray <= .01 * (cells & ~must).sum() and share >= .8))
            print('%s: %s: fence %s, %d pixels changed%s, %d of them outside of the draws; where the model changes nothing %d are 1 off and %d more; of the %d it changes %.2f %% are within 2, at most %d off; the least in one %s: %d' % (j, 'REFERENCE' if ok else 'ENDS HERE', fence, changed, '' if changed else ": NOTHING IS DRAWN with iOS's own programs", out, one_off, stray, must.sum(), 100 * share, near[must].max(), 'quad' if j == JOBS[0] else 'draw', min(each)))
        elif j == JOBS[1]:
            x = far(got[JOBS[0]]); ok = bool(fence and changed and x.max() <= 1); print("%s: %s: fence %s, %d pixels changed%s; %d differ from iOS's, by at most %d" % (j, 'GOES ON' if ok else 'ENDS HERE', fence, changed, '' if changed else ': NOTHING IS DRAWN with ours', (x > 0).sum(), x.max()))
        else:
            x = far(got[JOBS[2]]); still = (got[JOBS[2]] == before).all(-1); first = int((got[JOBS[1]] != got[JOBS[0]]).any(-1).sum()); ok = fence and not x.any() and first == 0
            print("%s: %s: fence %s, %d pixels differ from iOS's, by at most %d; %d of them where iOS's changed nothing; in the recorded pass %d" % (j, 'PASSED' if ok else 'FAILED', fence, (x > 0).sum(), x.max(), ((x > 0) & still).sum(), first))
        if not ok: print('what follows must not run'); return 1
    print('PROVEN for these draws'); return 0


def test(o):
    """the reader must say what is so, for results made up here"""
    import contextlib, io, tempfile
    t = tempfile.mkdtemp(); [shutil.copy2(os.path.join(o, x), t) for x in ('pred.txt', 'pred.sha256', 'before.bgra', 'blocks.bin', 'draws.txt', 'recorded.bin', 'recorded.txt')]; D = load(o); before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); live, rec = model(o, D)[0], pass_model(o); ok = []; stop = 'what follows must not run'
    rim = np.argwhere((live != before).any(-1)); shut = np.argwhere((live == before).all(-1)); mine = np.argwhere((rec != before).any(-1)); rnd = np.random.RandomState(2); good, late = 'RESULT fence Signalled', 'RESULT fence TimedOut'
    def bit(a, at, c=0, by=1): b = a.copy(); b[tuple(at)][c] ^= by; return b
    def some(a, L): b = a.copy(); z = L[rnd.rand(len(L)) < .2]; b[z[:, 0], z[:, 1], 0] ^= 1; return b
    near, nearrec = some(live, rim), some(rec, mine); in_ = shut[(shut[:, 0] > 10) & (shut[:, 0] < 200) & (shut[:, 1] > 400) & (shut[:, 1] < 760)]; few = live.copy(); z = in_[::max(1, len(in_) // 100)][:100]; few[z[:, 0], z[:, 1], 1] ^= 1
    # what rimpic's jobs would have given: the coordinates of a cell over the whole target
    wrong = model(o, [d[:5] + tuple(a + (b - a) * q for a, b, q in ((d[5], d[7], d[1] / W), (d[6], d[8], d[2] / H), (d[5], d[7], (d[1] + d[3]) / W), (d[6], d[8], (d[2] + d[4]) / H))) + d[9:] for d in D])[0]
    def case(name, want, pics, fence=good, at=0):
        shutil.rmtree(t + '/out', ignore_errors=True)
        for n, (j, a) in enumerate(zip(JOBS, pics)):
            os.makedirs('%s/out/%s' % (t, j)); open('%s/out/%s/log.txt' % (t, j), 'w').write((fence if n >= at else good) + '\n')
            if a is not None: open('%s/out/%s/picture.bgra' % (t, j), 'wb').write(a.tobytes())
        s = io.StringIO()
        with contextlib.redirect_stdout(s): e = read(t)
        l = s.getvalue().strip().split('\n'); said = [x.split(':')[0] for x in l if ': fence' in x]; right = l[-1].startswith(want) and (e == 0) == want.startswith('PROVEN') and (want != stop or said == list(JOBS[:at + 1])); ok.append(right); print('%-88s %s: %s' % (name, 'as it must be' if right else 'WRONG', ' | '.join(l)[-110:]))
    case('all as the model', 'PROVEN', (rec, rec, live, live)); case('nothing run', JOBS[0] + ': not run', ()); case('iOS one step off the model in a fifth, ours the same', 'PROVEN', (nearrec, nearrec, near, near)); case('a hundred pixels of iOS one step off where the model leaves them alone, ours the same', 'PROVEN', (rec, rec, few, few))
    case('iOS draws nothing', stop, (before, before, live, live)); case('iOS draws, ours nothing', stop, (rec, before, live, live), good, 1); case('ours in the recorded pass 2 steps off in one pixel', stop, (rec, bit(rec, mine[0], 0, 2), live, live), good, 1); case('ours in the recorded pass one step off, and the table right', stop, (rec, bit(rec, mine[0]), live, live), good, 3)
    case("the table as rimpic's jobs had it", stop, (rec, rec, wrong, wrong), good, 2); turned = pass_model(o, turn=1); case('the recorded pass not as the model has it, ours the same', 'PROVEN', (turned, turned, live, live)); case('the recorded pass not as the model has it, ours as the model', stop, (turned, rec, live, live), good, 1); case('one bit in the recorded pass outside of its draws', stop, (bit(rec, (0, 0)), rec, live, live))
    gone = live.copy(); d = D[5]; gone[d[2]:d[2] + d[4], d[1]:d[1] + d[3]] = before[d[2]:d[2] + d[4], d[1]:d[1] + d[3]]; case('one draw of the table changes nothing', stop, (rec, rec, gone, gone), good, 2)
    case('one bit in ours, in a rim', stop, (rec, rec, live, bit(live, rim[len(rim) // 2])), good, 3); case('one bit in ours where iOS discards', stop, (rec, rec, live, bit(live, shut[len(shut) // 2], 2)), good, 3); case('one bit in iOS outside of the cells', stop, (rec, rec, bit(live, (0, 0)), live), good, 2)
    odd = bit(live, z[0], 1, 4); case('a pixel of iOS four steps off where the model leaves it alone, ours the same', 'PROVEN', (rec, rec, odd, odd)); case('the same, ours as the model', stop, (rec, rec, odd, live), good, 3); case('iOS with the normals of the table turned', stop, (rec, rec, *[model(o, D, turn=1)[0]] * 2), good, 2)
    for n in range(4): case('no fence in the %d.' % (n + 1), stop, (rec, rec, live, live), late, n)
    case('the last missing', JOBS[3] + ': NO PICTURE', (rec, rec, live, None)); shutil.rmtree(t)
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(table=table, bar=bar, read=read, test=test)
    if len(A) != 2 or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1])))
