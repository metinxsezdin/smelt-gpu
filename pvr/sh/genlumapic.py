#!/usr/bin/env python3
"""lumapic: iOS's luma_boost (4848f9) drawn by our program (compiler/src/lumafrag.rs) beside iOS's own live one, in one pass of 16 draws over noise.
usage: genlumapic.py table DIR IOS   DIR/blocks.bin (16 x 256 bytes, buffer 1 of each draw), curves.bin (3 x 128 texels), draws.txt, before.bgra (780x1740) and table.txt (how many pixels each mistake would change, by the model).
                                     IOS: a file with iOS's three halves (bytes 0, 2, 4 of buffer 1) in the first line and its curve's 128 bytes in the second, out of a recorded pass
       genlumapic.py bar DIR         DIR/pred.txt, pred.sha256, README.txt and run.sh, when DIR has jobs/, ui_replay, COMMIT and STATE.txt from their maker (platform/src/uiown.rs)
       genlumapic.py read DIR        the bar       genlumapic.py test DIR      the reader's test, with made-up results"""
import hashlib, os, shutil, struct, sys
import numpy as np
P = os.environ['PVRSP']; W, H = 780, 1740; CW, CH, GX, GY = 372, 200, 392, 216; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); lit = lambda i: struct.unpack('<f', struct.pack('<I', i))[0]
JOBS = ('1-ours-one', '2-live', '3-ours')                                           # in the order they run
CURVES = ("iOS's", 'one of 128 random texels', 'a ramp downwards, 255 at 0')
# (a, b, c) = the halves at bytes 0, 2 and 4, None: iOS's own; the curve; what for
DRAWS = [(None, 0, "iOS's draw"), (None, 1, "iOS's constants, another curve"), (None, 2, "iOS's constants, another curve"), ((1, 1, 1), 0, 'a full boost'), ((1, 1, 1), 1, 'every step of the curve'), ((.5, 1, -1), 1, 'darker'), ((1, 2, .5), 1, 'the curve is asked beyond its end'),
         ((1, .5, .5), 2, 'half of the curve'), ((.3333, .7, .77), 1, 'a product that is rounded'), ((0, 1, 1), 1, 'no boost: the picture stays'), ((3, 1, 1), 2, 'most colours over 1'), ((-.3, 1.3, .6), 0, 'darker, beyond the end'), ((1, 0, 1), 2, 'the first texel alone'),
         ((1, -1, 1), 1, "before the curve's beginning"), ((.1, .9, .2), 1, 'a small boost'), ((.7, .33, 1.1), 1, 'a third of the curve')]


def table(o, ios):
    os.makedirs(o, exist_ok=True); l = open(ios).read().split('\n'); own = [float(x) for x in l[0].split()]; curve = [int(x) for x in l[1].split()]; assert len(own) == 3 and len(curve) == 128
    rnd = np.random.RandomState(20261225); c = [curve, list(rnd.randint(0, 256, 128)), [255 - 2 * i - i // 127 for i in range(128)]]; open(o + '/curves.bin', 'wb').write(b''.join(bytes(int(v) for v in x) for x in c)); blocks = b''; t = ''
    for i, (k, cv, _) in enumerate(DRAWS): blocks += struct.pack('<3e', *(k or own)) + bytes(250); t += '%d %d %d %d %d %d\n' % (4 + GX * (i % 2), 6 + GY * (i // 2), CW, CH, cv, i)
    open(o + '/blocks.bin', 'wb').write(blocks); open(o + '/draws.txt', 'w').write(t)
    # below: on the left half of each cell every colour by itself; on the right greys of every level with colours near them, so that every part of a curve is asked
    b = rnd.randint(0, 256, (H, W, 4)); g = np.clip(rnd.randint(0, 256, (H, W, 1)) + rnd.randint(-24, 25, (H, W, 3)), 0, 255); b[..., :3] = np.where(((np.arange(W) - 4) % GX < CW // 2)[:, None], b[..., :3], g); open(o + '/before.bgra', 'wb').write(b.astype(np.uint8).tobytes())
    D = load(o); base = model(o, D); say = ["halves a, b, c (bytes 0, 2, 4) of each draw, its curve (0 iOS's, 1 random, 2 a ramp downwards), and how many of its %d pixels the boost changes:" % (CW * CH)]
    for d in D: x = np.s_[d[1]:d[1] + d[3], d[0]:d[0] + d[2]]; say.append('  %2d: %8.4f %8.4f %8.4f  curve %d  %6d  %s' % (d[5], *struct.unpack_from('<3e', blocks, 256 * d[5]), d[4], (base[x] != b[x]).any(-1).sum(), DRAWS[d[5]][2]))
    for what, k in (('red and blue exchanged', dict(swap=1)), ('the luma not times b', dict(b=1.)), ('the product not rounded to a half', dict(prod=0)), ('no rounding to halves at all', dict(rounds=0)), ("the curve's scale left out", dict(scale=0)), ('the curve read one texel on', dict(off=1)), ('no value between two texels', dict(near=1)),
                    ('the place between two texels at 8 bits, cut off', dict(fine=256)), ('the curve goes round at its ends', dict(wrap=1)), ('alpha boosted as well', dict(alpha=1)), ('c left out', dict(c=1.))):
        x = np.abs(model(o, D, **k).astype(int) - base.astype(int)).max(-1); say.append('%8d of %d pixels change, by up to %3d, if: %s' % ((x > 0).sum(), 16 * CW * CH, x.max(), what))
    open(o + '/table.txt', 'w').write('\n'.join(say) + '\n'); print('\n'.join(say))


def load(o): return [tuple(int(x) for x in l.split()) for l in open(o + '/draws.txt')]


def model(o, D, swap=0, b=None, c=None, prod=1, rounds=1, scale=1, off=0, near=0, fine=None, wrap=0, alpha=0, only=None):
    """iOS's module on every pixel, in doubles but for the halves its live program has"""
    B = open(o + '/blocks.bin', 'rb').read(); C = np.frombuffer(open(o + '/curves.bin', 'rb').read(), np.uint8).reshape(3, 128) / 255.; out = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4).copy(); h = (lambda x: np.asarray(x, float).astype(np.float16).astype(float)) if rounds else (lambda x: np.asarray(x, float))
    for X, Y, w, hh, cv, k in D:
        if only is not None and k != only: continue
        A, Bb, Cc = struct.unpack_from('<3e', B, 256 * k); Bb = Bb if b is None else b; Cc = Cc if c is None else c; K = float(h(A * Cc)) if prod else A * Cc; p = out[Y:Y + hh, X:X + w] / 255.; r, bl = (p[..., 0], p[..., 2]) if swap else (p[..., 2], p[..., 0])
        s = h(Bb * h(lit(0x3d93e000) * bl + (lit(0x3e59c000) * r + lit(0x3f372000) * p[..., 1]))); u = (s * (lit(0x3f7e0000) if scale else 1.) + 1 / 256.) * 128 - .5 + off
        if near: u = np.floor(u + .5)
        i = np.floor(u); q = u - i; q = q if fine is None else np.floor(q * fine) / fine; at = (lambda j: C[cv][(j.astype(int) % 128) if wrap else np.clip(j, 0, 127).astype(int)]); e = at(i) * (1 - q) + at(i + 1) * q; v = h(K * e)[..., None]
        z = np.clip(h(v + p), 0, 1); z = np.floor(z * 255 + .5).astype(np.uint8); z[..., 3] = z[..., 3] if alpha else out[Y:Y + hh, X:X + w, 3]; out[Y:Y + hh, X:X + w] = z
    return out


PRED = """Frozen before the run. What is asked: does OUR program of iOS's luma_boost (compiler/src/lumafrag.rs) draw what iOS's OWN live program (4848f9) draws, with a curve that is not XR?
WHAT IT IS: the vendor's compile of our own shader (capnext l_k), with the constants in other registers. By a second reader, written after that capture was seen, its three colours are iOS's calculation with every rounding; by the
frozen one it was no good. So this picture is what counts. Not shown by any picture yet:
  - that its own reading of the curve (R8Unorm, 128x1, in rows) is iOS's. The texture's words are the same for both programs, and iOS's program had them in 3,263 recorded passes that were EQUAL;
  - alpha: that the program hands the picture's own on is a reading, the group is not decoded;
  - h(c a): iOS makes it in a program that runs once a draw, ours is given it by the CPU.
THE PASS: 780x1740 BGRA8, loaded with noise (before.bgra), 16 draws of 372x200 pixels that do not touch, each with constants and a curve of its own (below). Three have iOS's constants, two of those another curve; the others are made here, so that each part of
the calculation shows. No draw gives an infinite or undefined product: about those this package says nothing.

THREE SUBMITS OF OURS, in this order, each once, each in a process of its own (ui_replay --draws, which loads the noise):
  1-ours-one   the first draw alone (iOS's constants and curve), our program.   GOES ON if the fence came in time, no pixel outside of its cell changed, and at least 99 %% of the pixels in it are within 2 steps of the model.
  2-live       iOS's program, 16 draws.          THE REFERENCE under the same condition over all cells. The model only says that draws, constants and curves lay where the program reads; it decides nothing about ours.
  3-ours       our program, the same 16 draws.   PASSED: every one of the 1,357,200 pixels is 2-live's, bit for bit; and the first cell of 1-ours-one is 2-live's too.
PROVEN for these draws only if 3-ours PASSED. The first that is not as it must be ends the run; so does a late or bad fence, a hang, a reboot, a lost phone. Nothing is run a second time.
If 3-ours differs, that is the result: how many pixels, by how much, and in which draws.

HOW SHARP IT IS, by the model:
%(table)s
WHAT THE JOBS ARE: made from the phone's own cache of iOS's pipelines by the maker in platform/src/uiown.rs (%(commit)s), each through every check a job of ours passes before a kick, and read back: each draw starts the program it
should (by its sum), and the draws' state is the same in 2-live and 3-ours, word for word. Read once more by a reader of its own.
%(state)s
EXPECTED: all three as they should be.

WHAT IS RUN:
%(files)s
The reader that decides is genlumapic.py in this folder.
"""
README = """lumapic: iOS's luma_boost (4848f9, 1.38 %% of the fragment binds) by OUR program beside iOS's live one. NOT run. The bar is pred.txt; read it first.
Written by pvr/sh/genlumapic.py; the jobs by the maker in platform/src/uiown.rs (%(commit)s).
WHAT IT SUBMITS: THREE GPU SUBMITS OF OURS by our own driver, none by the vendor's, each in a process of its own through ui_replay --draws, iOS off, no retry:
  1-ours-one   ONE draw with our program. It reads the picture in place and samples a texture: programs of ours have done each (matpic2, blurpic2), none both. Alone and first, so that a hang would show here.
  2-live       16 draws with iOS's own program: the reference.
  3-ours       the same 16 draws with ours.
TIME LIMITS: a fence later than 5 ms after the kick, or later than 20 ms with the kick itself, counts as a hang; the program waits for it 1 s at most, and the process has 20 s. run.sh ends at the first late or bad fence, at any exit of the kicker but 0, and at the first picture that is not as
the bar says. About half a minute in all.
IT NEEDS THE USER'S YES before it runs. run.sh looks for a dark screen before each job (hybrid/sources/dark.sh). Recordings and iOS's program are in the jobs: this folder never goes into git.
RUN (coordinator only, iOS off, the phone LOCKED):  sh $PVRSP/lumapic/run.sh     it takes the phone's lock itself, moves PHONE-STOP aside and back.
THE BAR, any time after:  python3 $PVRSP/lumapic/genlumapic.py read $PVRSP/lumapic
"""


def bar(o):
    if os.path.exists(o + '/out'): raise SystemExit(o + '/out exists: already run')
    r = open(P + '/rimpic/run.sh').read()
    if 'genrimpic.py read' not in r or r.count('D=$PVRSP/rimpic;') != 1: raise SystemExit("run.sh: not rimpic's")
    r = r.replace('genrimpic', 'genlumapic').replace('rimpic', 'lumapic'); open(o + '/run.sh', 'w').write(r); shutil.copy2(os.path.abspath(__file__), o); commit = open(o + '/COMMIT').read().strip(); st = open(o + '/STATE.txt').read().strip()
    out = [P + x for x in ('/ios3pm/pm4/tri.cmd', '/ios3pm/pm4/tri_va.bin', '/hybrid/sources/dark.sh')]; names = out + sorted(os.path.join(a, x) for a, _, l in os.walk(o) for x in l if x not in ('pred.txt', 'pred.sha256', 'README.txt') and '__pycache__' not in a); open(o + '/README.txt', 'w').write(README % {'commit': commit})
    open(o + '/pred.txt', 'w').write(PRED % {'table': ''.join('  ' + l for l in open(o + '/table.txt')).rstrip('\n'), 'commit': commit, 'state': '\n'.join('  ' + l for l in st.split('\n')), 'files': '\n'.join('%s  %s' % (sha(x), os.path.relpath(x, o)) for x in names)}); open(o + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(o + '/pred.txt')); print(open(o + '/pred.sha256').read().strip())


def read(o):
    if open(o + '/pred.sha256').read().split()[0] != sha(o + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    D = load(o); before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); cell = lambda d: np.s_[d[1]:d[1] + d[3], d[0]:d[0] + d[2]]; whole = model(o, D); one = model(o, D[:1]); got = {}
    for j in JOBS:
        p = '%s/out/%s/' % (o, j)
        if not os.path.exists(p + 'picture.bgra'): print('%s: %s' % (j, 'NO PICTURE' if os.path.exists(p + 'log.txt') else 'not run')); return 1
        a = np.frombuffer(open(p + 'picture.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); got[j] = a; fence = 'RESULT fence Signalled' in open(p + 'log.txt').read()
        if j != '3-ours':
            L = D[:1] if j == JOBS[0] else D; near = np.abs(a.astype(int) - (one if j == JOBS[0] else whole).astype(int)).max(-1); cells = np.zeros((H, W), bool)
            for d in L: cells[cell(d)] = True
            out = int((a != before).any(-1)[~cells].sum()); share = [(near[cell(d)] <= 2).mean() for d in L]; ok = fence and out == 0 and (near[cells] <= 2).mean() >= .99
            print('%s: %s: fence %s, %d pixels changed outside of the cells; in them %.2f %% are within 2 of the model (the worst draw: %.2f %%), %.2f %% are it, at most %d off' % (j, ('GOES ON' if j == JOBS[0] else 'REFERENCE') if ok else 'ENDS HERE', fence, out, 100 * (near[cells] <= 2).mean(), 100 * min(share), 100 * (near[cells] == 0).mean(), near[cells].max()))
        else:
            x = np.abs(a.astype(int) - got['2-live'].astype(int)); m = x.max(-1); first = int((got[JOBS[0]][cell(D[0])] != got['2-live'][cell(D[0])]).any(-1).sum()); ok = fence and not x.any() and first == 0
            print("%s: %s: fence %s, %d pixels differ from iOS's, by at most %d; in alpha %d; in the draws %s; in the first cell of %s %d" % (j, 'PASSED' if ok else 'FAILED', fence, (m > 0).sum(), m.max(), (x[..., 3] > 0).sum(), {d[5]: n for d in D if (n := int((m[cell(d)] > 0).sum()))} or 'none', JOBS[0], first))
        if not ok: print('what follows must not run'); return 1
    print('PROVEN for these draws'); return 0


def test(o):
    """the reader must say what is so, for results made up here"""
    import contextlib, io, tempfile
    t = tempfile.mkdtemp(); [shutil.copy2(os.path.join(o, x), t) for x in ('pred.txt', 'pred.sha256', 'before.bgra', 'blocks.bin', 'curves.bin', 'draws.txt')]; D = load(o); before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); live, one = model(o, D), model(o, D[:1]); ok = []; stop = 'what follows must not run'
    rnd = np.random.RandomState(2)
    def bit(a, at, c=0): b = a.copy(); b[at][c] ^= 1; return b
    def some(a, share, by): b = a.copy(); z = rnd.rand(H, W) < share; z &= (live != before).any(-1); b[z, 1] ^= by; return b
    def case(name, want, pics, fence='RESULT fence Signalled'):
        shutil.rmtree(t + '/out', ignore_errors=True)
        for j, a in zip(JOBS, pics):
            os.makedirs('%s/out/%s' % (t, j)); open('%s/out/%s/log.txt' % (t, j), 'w').write(fence + '\n')
            if a is not None: open('%s/out/%s/picture.bgra' % (t, j), 'wb').write(a.tobytes())
        s = io.StringIO()
        with contextlib.redirect_stdout(s): e = read(t)
        l = s.getvalue().strip().split('\n'); good = l[-1].startswith(want) and (e == 0) == want.startswith('PROVEN'); ok.append(good); print('%-86s %s: %s' % (name, 'as it must be' if good else 'WRONG', ' | '.join(l)[-120:]))
    cell = np.s_[6:6 + CH, 4:4 + CW]; near = some(live, .4, 1); nearone = one.copy(); nearone[cell] = near[cell]; fine, fineone = model(o, D, fine=256), model(o, D[:1], fine=256)
    case('all as the model', 'PROVEN', (one, live, live)); case('nothing run', JOBS[0] + ': not run', ()); case('iOS one step off the model in 40 of 100, ours the same', 'PROVEN', (nearone, near, near)); case('iOS cuts the place between two texels off at 8 bits, ours the same', 'PROVEN', (fineone, fine, fine))
    case('one bit in ours', stop, (one, live, bit(live, (50, 50)))); case('one bit in the alpha of ours', stop, (one, live, bit(live, (50, 500), 3))); case('one bit in ours outside of the cells', stop, (one, live, bit(live, (0, 0)))); case('one bit in iOS outside of the cells', stop, (one, bit(live, (0, 0)), live))
    case('iOS four steps off in 3 of 100', stop, (one, some(live, .03, 4), live)); case('the first draw drew nothing', stop, (before, live, live)); case('the first draw with the curve one texel on', stop, (one, model(o, D, off=1), live)); case('iOS with c left out', stop, (one, model(o, D, c=1.), live))
    case('no fence', stop, (one, live, live), 'RESULT fence TimedOut'); case('the last missing', JOBS[2] + ': NO PICTURE', (one, live, None)); case('the first cell of the first job another', stop, (nearone, live, live)); shutil.rmtree(t)
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(table=table, bar=bar, read=read, test=test)
    if len(A) != (3 if A[:1] == ['table'] else 2) or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1]), *A[2:]))
