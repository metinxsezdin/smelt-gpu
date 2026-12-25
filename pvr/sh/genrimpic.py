#!/usr/bin/env python3
"""rimpic2: iOS's four rims (fixed_frag b20a27 and 80d4bb) drawn by our two programs (compiler/src/rimfrag.rs) beside iOS's own live ones, in one pass of 16 draws over noise.
The first package, rimpic (2026-12-25), sent our program first, inside the state iOS's has for its discard: nothing was drawn. Its folder has its own copy of this script as it was then.
usage: genrimpic.py table DIR     DIR/blocks.bin (16 x 512 bytes, buffer 1 of each draw), draws.txt, before.bgra (780x1740) and table.txt (how many pixels each mistake would change, by the model)
       genrimpic.py bar DIR       DIR/pred.txt, pred.sha256, README.txt and run.sh, when DIR has jobs/, ui_replay and COMMIT from their maker (platform/src/uiown.rs)
       genrimpic.py read DIR      the bar       genrimpic.py test DIR      the reader's test, with made-up results
14 draws have constants that iOS had (run1), two are made here: the outline's normal turned, other colours. iOS's scales go through them, the three pairs that were seen (SCALES). Each shows two sides and a corner of its outline, another corner from draw to draw."""
import hashlib, os, pickle, shutil, struct, sys
import numpy as np
P = os.environ['PVRSP']; W, H = 780, 1740; CW, CH, GX, GY = 372, 200, 392, 216; f = np.float32; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); lit = lambda i: struct.unpack('<f', struct.pack('<I', i))[0]
JOBS = ('1-live-one', '2-ours-one', '3-live', '4-ours')                                           # in the order they run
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
    D = load(o); base = model(o, D); say = [share(), 'scales (148, 150) and limit (136) of the draws: ' + ', '.join('%.4f %.4f %.4f in %d' % (*[struct.unpack('<e', struct.pack('<H', z))[0] for z in q], sum(i % 5 == k for i in range(8)) * 2) for k, q in enumerate(SCALES)), 'draws %d: %d of a box, %d of a corner; pixels %d' % (len(D), sum(d[0] == 'box' for d in D), sum(d[0] == 'corner' for d in D), len(D) * CW * CH)]
    inside = np.zeros((H, W), bool); 
    for d in D: inside[d[2]:d[2] + d[4], d[1]:d[1] + d[3]] = True
    say.append('pixels that the draws change: %d; where every rim is under .0001: %d, and of those the model changes %d' % ((base[0] != b).any(-1).sum(), base[1].sum(), ((base[0] != b).any(-1) & base[1]).sum()))
    for what, k in (('colours A and B exchanged', dict(swap=1)), ('lights exchanged', dict(light=-1)), ('the pressing of rims 3 and 4 left out', dict(press=0)), ('the corner as a box', dict(box=1)), ('the matrix not rounded to halves', dict(rounds=0)), ('x and y exchanged in the normal', dict(turn=1)), ('the soft share .75 as 1', dict(soft=1.)), ('the limit left out', dict(lim=9.)), ('the last scale left out', dict(s148=1.)), ("run1's scales in every draw", dict(run1=1))):
        m = model(o, D, **k)[0]; x = np.abs(m.astype(int) - base[0].astype(int)).max(-1); say.append('%7d of %d pixels change, by up to %3d, if: %s' % ((x > 0).sum(), inside.sum(), x.max(), what))
    open(o + '/table.txt', 'w').write('\n'.join(say) + '\n'); print('\n'.join(say))


def load(o): return [(l[0], *map(int, l[1:5]), *(struct.unpack('>f', bytes.fromhex(z))[0] for z in l[5:9]), int(l[9])) for l in (x.split() for x in open(o + '/draws.txt'))]


def model(o, D, swap=0, light=1, press=1, box=0, rounds=1, turn=0, soft=None, lim=None, s148=None, only=None, run1=0):
    """iOS's module on every pixel, in doubles but for the halves its live programs have -> (the picture, where all rims together are under .0001)"""
    B = open(o + '/blocks.bin', 'rb').read(); out = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4).copy(); none = np.zeros((H, W), bool); h = (lambda x: np.asarray(x).astype(np.float16).astype(np.float64)); hm = h if rounds else (lambda x: x); sat = lambda x: np.clip(x, 0, 1)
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
WHAT HAPPENED BEFORE: rimpic, 2026-12-25 01:58. Its one submit was draw 0 with our program inside iOS's own state: the fence came in time, and no pixel changed. iOS's program was not sent, so that run does not say whether the draw changes anything at all.
WHAT IS NEW: iOS's two pipelines have bit 26 in item 1 of the state (042e0f00), and their programs one group, 800041dc. In the phone's cache 115 pipelines have both and 707 neither. Our programs, which leave the discard out, have no such group. The vendor's
  own compile of just these two programs (caprims3) stands in the state 022e0f00, as 693 pipelines of the cache; ours now does too. That this was the reason is LIKELY, NOT SHOWN: two captures with a discard (capnext d_yes, caprims b_all) have the group
  without the bit, so the bit is not decoded. They are one sample, no depth, no early tests, all of colour 0 written, as here; but there the discard is OpKill and not a demotion, the pipeline has no depth state set per draw, and the pass is no render pass
  with ordered reads. Which of the three takes the bit away is not known. It does not matter for ours: under the phone's own conditions no program without the group has the bit, 707 of 707.
THE WORD WE SEND FOR THE FIRST TIME WITH THESE PROGRAMS: item 1 of the state, 022e0f00. It is the vendor's own for them, out of caprims3, where they were compiled with a vertex program of ours. Here they stand behind iOS's vertex program, whose state is kept in
  every other word. The word itself is not new behind it: the colour matrix, the two that work in place and the blur drew iOS's pictures with it.
WHAT THEY ARE: the vendor's compile of our own shader (caprims3 b_s and c_s, iOS's calculation by its frozen bar), with the constants in other registers. iOS's programs DISCARD a pixel where the rims add up to under .0001, ours write the picture's own
  value there, times the draw's two scales: on paper the same 8-bit value for every pair our condition takes. The three pairs seen so far are all here. Reciprocals of constants are made by the CPU, exactly rounded, where iOS's program asks the GPU: the last bit may differ.
THE PASS: 780x1740 BGRA8, loaded with noise (before.bgra), 16 draws of 372x200 pixels that do not touch, 8 along a box and 8 along a corner: the same as rimpic's. 14 have constants iOS had in run1 but for the scales and the limit, which are put in from the
  pairs seen (below); two are made here (the normal turned, other colours). No depth, no stencil.

FOUR SUBMITS OF OURS, in this order, each once, each in a process of its own (ui_replay --draws, which loads the noise):
  1-live-one   draw 0 alone, iOS's program.      REFERENCE if the fence came in time, no pixel outside of its cell changed, in the cell no pixel that the model leaves alone is more than 1 step from what it was, and of those the model changes at least
               99 %% are within 2 steps of it. If it changes NOTHING, the draw itself or the job was at fault in rimpic, not our program or its state; the run ends there.
  2-ours-one   draw 0 alone, our program.        GOES ON if the fence came in time, no pixel is more than 1 step from 1-live-one's, and it changed something.
  3-live       iOS's programs, 16 draws.         REFERENCE under the conditions of the first over all cells, and its first cell is 1-live-one's.
  4-ours       our programs, the same 16 draws.  PASSED: every one of the 1,357,200 pixels is 3-live's, bit for bit; and the first cell of 2-ours-one is 3-live's too.
WHAT THE FIRST TWO SAY ABOUT THE REASON, whatever comes behind them:
  the reading holds       if 1-live-one changes pixels and 2-ours-one, the same draw with 022e0f00, changes the same ones: then rimpic failed by the state. (Two things changed since: the state, and iOS's draw in front. The second is a job of its own.)
  the reading is wrong    if 1-live-one changes pixels and 2-ours-one none: then something else holds our pixels back.
  ours draws, but other   if 2-ours-one changes pixels and any is more than 1 step from 1-live-one's: the pixels are let through, so the state was in the way, but the program or what it is given is not iOS's. The run ends there.
  nothing is learned      if 1-live-one changes nothing: the draw was chosen wrongly, or the job is wrong, and rimpic says nothing about the bit either.
PROVEN for these draws only if 4-ours PASSED. The first that is not as it must be ends the run; so does a late or bad fence, a hang, a reboot, a lost phone. Nothing is run a second time.
If 4-ours differs, that is the result: how many pixels, by how much, and whether they lie where iOS discards.

HOW SHARP IT IS, by the model (which no picture has confirmed yet):
%(table)s
WHAT THE JOBS ARE: made from the phone's own cache of iOS's pipelines by the maker in platform/src/uiown.rs (%(commit)s), each through every check a job of ours passes before a kick (one of them now refuses rimpic's combination), and read back: each draw
starts the program it should (by its sum), and the state is iOS's but for item 1 of ours.
%(state)s
EXPECTED: all four as they should be; perhaps a few pixels of 4-ours one step off, for the reciprocals. Then it is NOT PASSED.

WHAT IS RUN:
%(files)s
The reader that decides is genrimpic.py in this folder.
"""
README = """rimpic2: iOS's four rims (fixed_frag b20a27 and 80d4bb, 1.46 and 1.47 %% of the fragment binds) by OUR programs beside iOS's live ones. NOT run. The bar is pred.txt; read it first.
Written by pvr/sh/genrimpic.py; the jobs by the maker in platform/src/uiown.rs (%(commit)s). It follows rimpic, whose one submit drew nothing.
WHAT IT SUBMITS: FOUR GPU SUBMITS OF OURS by our own driver, none by the vendor's, each in a process of its own through ui_replay --draws, iOS off, no retry:
  1-live-one   ONE draw with iOS's own program: whether this draw changes anything at all.
  2-ours-one   the same draw with our program, now in the state the vendor gives programs without a discard.
  3-live       16 draws with iOS's own programs: the reference.
  4-ours       the same 16 draws with ours.
TIME LIMITS: a fence later than 5 ms after the kick, or later than 20 ms with the kick itself, counts as a hang; the program waits for it 1 s at most, and the process has 20 s. run.sh ends at the first late or bad fence, at any exit of the kicker but 0, and at the first picture that is not as
the bar says. About 40 seconds in all.
IT NEEDS THE USER'S YES before it runs. run.sh looks for a dark screen before each job (hybrid/sources/dark.sh). Recordings and iOS's programs are in the jobs: this folder never goes into git.
RUN (coordinator only, iOS off, the phone LOCKED):  sh $PVRSP/rimpic2/run.sh     it takes the phone's lock itself, moves PHONE-STOP aside and back.
THE BAR, any time after:  python3 $PVRSP/rimpic2/genrimpic.py read $PVRSP/rimpic2
"""


def bar(o):
    if os.path.exists(o + '/out'): raise SystemExit(o + '/out exists: already run')
    D = load(o); r = open(P + '/blurpic/run.sh').read(); x = 'one 2-live-noise && one 1-ours-recorded && one 3-ours-noise && echo "ALL THREE"'
    for a, c in ((x, 'one 1-live-one 0..1 && one 2-ours-one 0..1 && one 3-live 0..16 && one 4-ours 0..16 && echo "ALL FOUR"'), ('$D/genblurpic.py read', '$D/genrimpic.py read'), ('D=$PVRSP/blurpic;', 'D=$PVRSP/rimpic2;'), ('(PASSED|REFERENCE)', '(PASSED|REFERENCE|GOES ON)'), ('# run.sh: blurpic once', '# run.sh: rimpic2 once'), ('one() { # JOB', 'one() { # JOB DRAWS'), ('$O/$1 $D/jobs/$1 >', '$O/$1 $D/jobs/$1 --draws $2 >')):
        if r.count(a) != 1: raise SystemExit('run.sh: ' + a)
        r = r.replace(a, c)
    open(o + '/run.sh', 'w').write(r); r = r.replace('three submits of ours', 'four submits of ours'); open(o + '/run.sh', 'w').write(r); shutil.copy2(os.path.abspath(__file__), o); commit = open(o + '/COMMIT').read().strip(); st = open(o + '/STATE.txt').read().strip()
    out = [P + x for x in ('/ios3pm/pm4/tri.cmd', '/ios3pm/pm4/tri_va.bin', '/hybrid/sources/dark.sh')]; names = out + sorted(os.path.join(a, x) for a, _, l in os.walk(o) for x in l if x not in ('pred.txt', 'pred.sha256', 'README.txt') and '__pycache__' not in a and 'jobs-old' not in a); open(o + '/README.txt', 'w').write(README % {'commit': commit})
    open(o + '/pred.txt', 'w').write(PRED % {'table': ''.join('  ' + l for l in open(o + '/table.txt')).rstrip('\n'), 'commit': commit, 'state': '\n'.join('  ' + l for l in st.split('\n')), 'files': '\n'.join('%s  %s' % (sha(x), os.path.relpath(x, o)) for x in names)}); open(o + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(o + '/pred.txt')); print(open(o + '/pred.sha256').read().strip())


def read(o):
    if open(o + '/pred.sha256').read().split()[0] != sha(o + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    D = load(o); before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); X, Y, w, h = D[0][1:5]; cell = np.s_[Y:Y + h, X:X + w]; whole = model(o, D)[0]; one = before.copy(); one[cell] = whole[cell]; got = {}
    for j in JOBS:
        p = '%s/out/%s/' % (o, j)
        if not os.path.exists(p + 'picture.bgra'): print('%s: %s' % (j, 'NO PICTURE' if os.path.exists(p + 'log.txt') else 'not run')); return 1
        a = np.frombuffer(open(p + 'picture.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); got[j] = a; fence = 'RESULT fence Signalled' in open(p + 'log.txt').read(); changed = int((a != before).any(-1).sum()); far = lambda b: np.abs(a.astype(int) - b.astype(int)).max(-1)
        if 'live' in j:
            m = one if j == JOBS[0] else whole; must = (m != before).any(-1); near = far(m); cells = np.zeros((H, W), bool)
            for d in D[:1] if j == JOBS[0] else D: cells[d[2]:d[2] + d[4], d[1]:d[1] + d[3]] = True
            out = int((a != before).any(-1)[~cells].sum()); stray = int((near[cells & ~must] > 1).sum()); one_off = int((near[cells & ~must] == 1).sum()); share = (near[must] <= 2).mean(); first = 0 if j == JOBS[0] else int((a[cell] != got[JOBS[0]][cell]).any(-1).sum()); ok = fence and out == 0 and stray == 0 and share >= .99 and first == 0
            print('%s: %s: fence %s, %d pixels changed%s, %d of them outside of the cells; where the model changes nothing %d are 1 off and %d more; of the %d it changes %.2f %% are within 2, at most %d off%s' % (j, 'REFERENCE' if ok else 'ENDS HERE', fence, changed, '' if changed else ': NOTHING IS DRAWN with iOS\'s own program', out, one_off, stray, must.sum(), 100 * share, near[must].max(), '' if j == JOBS[0] else '; %d pixels of the first cell are not %s\'s' % (first, JOBS[0])))
        elif j == JOBS[1]:
            x = far(got[JOBS[0]]); ok = bool(fence and changed and x.max() <= 1); print("%s: %s: fence %s, %d pixels changed%s; %d differ from iOS's, by at most %d" % (j, 'GOES ON' if ok else 'ENDS HERE', fence, changed, '' if changed else ': NOTHING IS DRAWN with ours', (x > 0).sum(), x.max()))
        else:
            x = far(got[JOBS[2]]); still = (got[JOBS[2]] == before).all(-1); first = int((got[JOBS[1]][cell] != got[JOBS[2]][cell]).any(-1).sum()); ok = fence and not x.any() and first == 0
            print("%s: %s: fence %s, %d pixels differ from iOS's, by at most %d; %d of them where iOS's changed nothing; in the first cell of %s %d" % (j, 'PASSED' if ok else 'FAILED', fence, (x > 0).sum(), x.max(), ((x > 0) & still).sum(), JOBS[1], first))
        if not ok: print('what follows must not run'); return 1
    print('PROVEN for these draws'); return 0


def test(o):
    """the reader must say what is so, for results made up here"""
    import contextlib, io, tempfile
    t = tempfile.mkdtemp(); [shutil.copy2(os.path.join(o, x), t) for x in ('pred.txt', 'pred.sha256', 'before.bgra', 'blocks.bin', 'draws.txt')]; D = load(o); before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); live = model(o, D)[0]; X, Y, w, h = D[0][1:5]; cell = np.s_[Y:Y + h, X:X + w]; ok = []; stop = 'what follows must not run'
    def alone(a): b = before.copy(); b[cell] = a[cell]; return b
    one = alone(live); rim = np.argwhere((live != before).any(-1)); shut = np.argwhere((live == before).all(-1)); rnd = np.random.RandomState(2)
    def bit(a, at, c=0, by=1): b = a.copy(); b[tuple(at)][c] ^= by; return b
    near = live.copy(); s = rim[rnd.rand(len(rim)) < .2]; near[s[:, 0], s[:, 1], 0] ^= 1; bad = model(o, D, swap=1)[0]; badone = alone(model(o, D, turn=1)[0]); mine = np.argwhere((one != before).any(-1))
    in_ = shut[(shut[:, 0] > 10) & (shut[:, 0] < 200) & (shut[:, 1] > 400) & (shut[:, 1] < 760)]; few = live.copy(); z = in_[::max(1, len(in_) // 100)][:100]; few[z[:, 0], z[:, 1], 1] ^= 1; four = bit(live, z[0], 1, 4)
    def case(name, want, pics, fence='RESULT fence Signalled', at=0):
        shutil.rmtree(t + '/out', ignore_errors=True)
        for n, (j, a) in enumerate(zip(JOBS, pics)):
            os.makedirs('%s/out/%s' % (t, j)); open('%s/out/%s/log.txt' % (t, j), 'w').write((fence if n >= at else 'RESULT fence Signalled') + '\n')
            if a is not None: open('%s/out/%s/picture.bgra' % (t, j), 'wb').write(a.tobytes())
        s = io.StringIO()
        with contextlib.redirect_stdout(s): e = read(t)
        l = s.getvalue().strip().split('\n'); said = [x.split(':')[0] for x in l if ': fence' in x]; ends = len(pics) if want.startswith('PROVEN') else at + 1; good = l[-1].startswith(want) and (e == 0) == want.startswith('PROVEN') and (want != stop or said == list(JOBS[:ends])); ok.append(good); print('%-88s %s: %s' % (name, 'as it must be' if good else 'WRONG', ' | '.join(l)[-110:]))
    late = 'RESULT fence TimedOut'; good = 'RESULT fence Signalled'
    case('all as the model', 'PROVEN', (one, one, live, live)); case('nothing run', JOBS[0] + ': not run', ()); case('iOS one step off the model in a fifth, ours the same', 'PROVEN', (alone(near), alone(near), near, near)); case('a hundred pixels of iOS one step off where the model leaves them alone, ours the same', 'PROVEN', (one, one, few, few))
    case('iOS draws nothing', stop, (before, before, live, live)); case('iOS draws, ours nothing: rimpic', stop, (one, before, live, live), good, 1); case('ours alone 2 steps off in one pixel', stop, (one, bit(one, mine[0], 0, 2), live, live), good, 1); case('ours alone one step off, and then the whole right', stop, (one, bit(one, mine[0]), live, live), good, 3)
    case('one bit in ours, in a rim', stop, (one, one, live, bit(live, rim[len(rim) // 2])), good, 3); case('one bit in ours where iOS discards', stop, (one, one, live, bit(live, shut[len(shut) // 2], 2)), good, 3); case('one bit in iOS outside of the cells', stop, (one, one, bit(live, (0, 0)), live), good, 2)
    case('iOS four steps off where the model leaves it alone', stop, (one, one, four, four), good, 2); case('the first draw with its normal turned', stop, (badone, badone, live, live)); case('iOS with colours A and B exchanged', stop, (one, one, bad, bad), good, 2); case('the first cell of the 16 another than alone', stop, (one, one, bit(live, mine[0]), live), good, 2)
    for n in range(4): case('no fence in the %d.' % (n + 1), stop, (one, one, live, live), late, n)
    case('the last missing', JOBS[3] + ': NO PICTURE', (one, one, live, None)); shutil.rmtree(t)
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(table=table, bar=bar, read=read, test=test)
    if len(A) != 2 or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1])))
