#!/usr/bin/env python3
"""edrpic: iOS's edr_scale (e450fc) drawn by our program (compiler/src/edrfrag.rs) beside iOS's own live one, in one pass of 16 draws over noise.
usage: genedrpic.py table DIR IOS   DIR/blocks.bin (16 x 256 bytes: buffer 1 at 0, buffer 5 at 128), tables.bin (3 x 131,072 bytes, buffer 7), noises.bin (2 x 32x32 BGRA8), draws.txt, before.bgra (780x1740) and table.txt (how many pixels each mistake would
                                    change, by the model).      IOS: the front of three files out of a recorded pass, IOS-numbers.txt, IOS-tables.bin and IOS-noise.bgra (written by platform/src/uiown.rs, EDR_OUT)
       genedrpic.py bar DIR         DIR/pred.txt, pred.sha256, README.txt and run.sh, when DIR has jobs/, ui_replay, COMMIT and STATE.txt from their maker (platform/src/uiown.rs)
       genedrpic.py read DIR        the bar       genedrpic.py test DIR      the reader's test, with made-up results"""
import hashlib, os, shutil, struct, sys
import numpy as np
P = os.environ['PVRSP']; W, H = 780, 1740; CW, CH, GX, GY = 372, 200, 392, 216; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); lit = lambda i: struct.unpack('<f', struct.pack('<I', i))[0]
JOBS = ('1-live-one', '2-ours-one', '3-live', '4-ours')                             # in the order they run
# (a, b, m) = the halves at bytes 0 and 2 of buffer 1 and at 0 of buffer 5, None: iOS's own; the tables (0 iOS's, 1 random, 2 each half itself); the noise (0 iOS's, 1 random); what for
DRAWS = [(None, 0, 0, "iOS's draw"), (None, 0, 1, "iOS's numbers and tables, another noise"), (None, 1, 0, "iOS's numbers, other tables"), ((1, 1, 0), 2, 0, 'the picture again, but for the roundings'), ((1, 1, .25), 2, 1, 'the noise by itself'), ((2, 1, 0), 0, 0, 'twice as bright'),
         ((.5, 1.5, .1), 0, 1, 'both scales, some noise'), ((1, 1, 0), 1, 0, 'every place of the tables'), ((-1, 1, .05), 1, 1, 'below zero in front of the first table'), ((1, -1, .05), 1, 1, 'below zero in front of the second'), ((.3333, .77, .0625), 2, 1, 'products that are rounded'),
         ((8, 1, 0), 1, 0, 'far above one'), ((1, 1, -.5), 2, 1, 'an amount below zero'), ((0, 1, .5), 0, 1, 'the first place alone'), ((1, 2, .01), 0, 0, 'the second scale above one'), ((1.5, .25, .01), 1, 1, 'the second table near its beginning')]


def table(o, ios):
    os.makedirs(o, exist_ok=True); own = [float(x) for x in open(ios + '-numbers.txt').read().split('\n')[0].split()]; T = open(ios + '-tables.bin', 'rb').read(); N = open(ios + '-noise.bgra', 'rb').read(); assert (len(own), len(T), len(N)) == (3, 131072, 4096)
    rnd = np.random.RandomState(20261226); every = np.arange(32768, dtype=np.uint16) * 2; same = np.where((every & 0x7c00) == 0x7c00, 0x3c00, every).astype('<u2'); other = np.concatenate([rnd.rand(32768), rnd.rand(32768) * 1.1]).astype('<f2')
    open(o + '/tables.bin', 'wb').write(T + other.tobytes() + np.tile(same, 2).tobytes()); open(o + '/noises.bin', 'wb').write(N + rnd.randint(0, 256, 4096).astype(np.uint8).tobytes()); blocks = b''; t = ''
    for i, (k, tb, ns, _) in enumerate(DRAWS): a, b, m = k or own; blocks += struct.pack('<2e', a, b) + bytes(124) + struct.pack('<e', m) + bytes(126); t += '%d %d %d %d %d %d %d\n' % (4 + GX * (i % 2), 6 + GY * (i // 2), CW, CH, tb, ns, i)
    open(o + '/blocks.bin', 'wb').write(blocks); open(o + '/draws.txt', 'w').write(t)
    # below: opaque on the left half of each cell, any alpha on the right with no more colour than alpha; one pixel in eight black, one in eight with a single colour
    b = rnd.randint(0, 256, (H, W, 4)); al = np.where((np.arange(W) - 4) % GX < CW // 2, 255, b[..., 3]); b[..., :3] = b[..., :3] * al[..., None] // 255; b[..., 3] = al; r = rnd.randint(0, 8, (H, W)); b[r == 0, :3] = 0; q = rnd.randint(0, 3, (H, W)); b[..., :3] *= (r != 1)[..., None] | (np.arange(3) == q[..., None]); open(o + '/before.bgra', 'wb').write(b.astype(np.uint8).tobytes())
    D = load(o); base = model(o, D); say = ["halves a, b (bytes 0 and 2 of buffer 1) and m (buffer 5), the tables (0 iOS's, 1 random, 2 each half itself) and the noise (0 iOS's, 1 random) of each draw, and how many of its %d pixels change:" % (CW * CH)]
    for d in D: x = np.s_[d[1]:d[1] + d[3], d[0]:d[0] + d[2]]; say.append('  %2d: %8.4f %8.4f %8.4f  tables %d noise %d  %6d  %s' % (d[6], *struct.unpack_from('<2e', blocks, 256 * d[6]), *struct.unpack_from('<e', blocks, 256 * d[6] + 128), d[4], d[5], (base[x] != b[x]).any(-1).sum(), DRAWS[d[6]][3]))
    for what, k in (('red and blue exchanged in the noise', dict(swap=1)), ('the two scales exchanged', dict(ab=1)), ('the two tables exchanged', dict(tables=1)), ('the tables read one place on', dict(off=1)), ('no rounding to halves', dict(rounds=0)), ('noise on black as well', dict(black=0)), ('the noise not less a half', dict(half=0)), ('the noise a texel on', dict(shift=1)),
                    ('not divided by alpha', dict(div=0)), ('not times alpha at the end', dict(mul=0)), ('black asked of red alone', dict(black=2))):
        x = np.abs(model(o, D, **k).astype(int) - base.astype(int)).max(-1); say.append('%8d of %d pixels change, by up to %3d, if: %s' % ((x > 0).sum(), 16 * CW * CH, x.max(), what))
    open(o + '/table.txt', 'w').write('\n'.join(say) + '\n'); print('\n'.join(say))


def load(o): return [tuple(int(x) for x in l.split()) for l in open(o + '/draws.txt')]


def model(o, D, swap=0, ab=0, tables=0, off=0, rounds=1, black=1, half=1, shift=0, div=1, mul=1):
    """iOS's module on every pixel, in doubles but for the halves its live program has; a place in a table is a half's bits over two, always"""
    B = open(o + '/blocks.bin', 'rb').read(); T = np.frombuffer(open(o + '/tables.bin', 'rb').read(), '<f2').reshape(3, 2, 32768); N = np.frombuffer(open(o + '/noises.bin', 'rb').read(), np.uint8).reshape(2, 32, 32, 4) / 255.; out = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4).copy()
    half_ = lambda x: np.asarray(x, float).astype('<f2'); h = (lambda x: half_(x).astype(float)) if rounds else (lambda x: np.asarray(x, float))
    with np.errstate(all='ignore'):
        for X, Y, w, hh, tb, ns, k in D:
            a, b = struct.unpack_from('<2e', B, 256 * k); m, = struct.unpack_from('<e', B, 256 * k + 128); a, b = (b, a) if ab else (a, b); one, two = T[tb][::-1] if tables else T[tb]; look = lambda t, x: t[np.minimum((half_(x).view('<u2') >> 1).astype(int) + off, 32767)].astype(float)
            p = out[Y:Y + hh, X:X + w] / 255.; c, al = p[..., [2, 1, 0]], p[..., 3:]; x = h(a * c / np.maximum(al, lit(0x38d1c000)) if div else a * c); y = h(b * look(one, x)); yy, xx = np.mgrid[Y:Y + hh, X:X + w]; n = N[ns][yy % 32, (xx + shift) % 32]; n = n[..., [0, 1, 2] if swap else [2, 1, 0]]
            zero = (c == 0).all(-1, keepdims=True) if black == 1 else c[..., :1] == 0 if black == 2 else np.zeros_like(al, bool); z = ((n - (.5 if half else 0)) * np.where(zero, 0, m) + look(two, y)) * (al if mul else 1); z = np.floor(np.clip(np.nan_to_num(h(z)), 0, 1) * 255 + .5).astype(np.uint8); out[Y:Y + hh, X:X + w, :3] = z[..., [2, 1, 0]]
    return out


PRED = """Frozen before the run. What is asked: does OUR program of iOS's edr_scale (compiler/src/edrfrag.rs) draw what iOS's OWN live program (e450fc) draws, with a noise in BGRA8 and tables of 32,768 halves?
WHAT IT IS: the vendor's compile of our own shader (capaddr e_k), with four constants in other registers. By the readers the values that go into either table, and the end, have iOS's roundings. Not shown by any picture yet:
  - the look-ups themselves, whole numbers that the readers do not see. **They are the first loads from memory of a program of ours**: it is given the tables' addresses as numbers. A wrong place inside of the tables gives a wrong colour; the addresses are
    checked in the finished job against the bytes that lie there, and a half's bits over two are never more than 32,767, so no place is outside;
  - the group that takes the noise's amount: its register was seen as 2 and 6 only; here it is 2, as captured;
  - alpha: that the program hands the picture's own on is a reading.
THE PASS: 780x1740 BGRA8, loaded with noise (before.bgra), 16 draws of 372x200 pixels that do not touch, each with numbers, tables and a noise of its own (below).
NO DISCARD AND NO COORDINATES: the live program has no group 800041dc, its pipeline's state is 022e0f00, as luma_boost's, and stays as it is. The program takes a pixel's own place for the noise and no varying, so what was wrong in rimpic's jobs cannot be here.

FOUR SUBMITS OF OURS, in this order, each once, each in a process of its own (ui_replay --draws, which loads the noise):
  1-live-one   draw 0 alone (iOS's numbers, tables and noise), iOS's program.   REFERENCE if the fence came in time, no pixel outside of its cell changed, some in it did, and at least 80 %% of the pixels in it are within 2 steps of the model.
  2-ours-one   the same draw, our program.                                GOES ON if the fence came in time, no pixel is more than 1 step from 1-live-one's, and it changed something.
  3-live       iOS's program, 16 draws.          REFERENCE under the conditions of the first over all cells, and its first cell is 1-live-one's. The model only says that draws, numbers, tables and noise lay where the program reads; it decides nothing about ours.
  4-ours       our program, the same 16 draws.   PASSED: every one of the 1,357,200 pixels is 3-live's, bit for bit; and the first cell of 2-ours-one is 3-live's too.
PROVEN for these draws only if 4-ours PASSED. The first that is not as it must be ends the run; so does a late or bad fence, a hang, a reboot, a lost phone. Nothing is run a second time.
If 4-ours differs, that is the result: how many pixels, by how much, and in which draws.

HOW SHARP IT IS, by the model:
%(table)s
WHAT THE JOBS ARE: made from the phone's own cache of iOS's pipelines by the maker in platform/src/uiown.rs (%(commit)s), each through every check a job of ours passes before a kick, and read back: each draw starts the program it
should (by its sum), and the draws' state is the same with both programs, word for word. Read once more by a reader of its own.
%(state)s
EXPECTED: all four as they should be.

WHAT IS RUN:
%(files)s
The reader that decides is genedrpic.py in this folder.
"""
README = """edrpic: iOS's edr_scale (e450fc, 1.38 %% of the fragment binds) by OUR program beside iOS's live one. NOT run. The bar is pred.txt; read it first.
Written by pvr/sh/genedrpic.py; the jobs by the maker in platform/src/uiown.rs (%(commit)s).
WHAT IT SUBMITS: FOUR GPU SUBMITS OF OURS by our own driver, none by the vendor's, each in a process of its own through ui_replay --draws, iOS off, no retry:
  1-live-one   ONE draw with iOS's own program: that this draw changes something, and what.
  2-ours-one   the same draw with our program. A NEW KIND: it loads from memory at addresses that it is given. Alone, so that a hang would show here.
  3-live       16 draws with iOS's own program: the reference.
  4-ours       the same 16 draws with ours.
TIME LIMITS: a fence later than 5 ms after the kick, or later than 20 ms with the kick itself, counts as a hang; the program waits for it 1 s at most, and the process has 20 s. run.sh ends at the first late or bad fence, at any exit of the kicker but 0, and at the first picture that is not as
the bar says. About 40 seconds in all.
IT NEEDS THE USER'S YES before it runs. run.sh looks for a dark screen before each job (hybrid/sources/dark.sh). Recordings and iOS's program are in the jobs: this folder never goes into git.
RUN (coordinator only, iOS off, the phone LOCKED):  sh $PVRSP/edrpic/run.sh     it takes the phone's lock itself, moves PHONE-STOP aside and back.
THE BAR, any time after:  python3 $PVRSP/edrpic/genedrpic.py read $PVRSP/edrpic
"""


def bar(o):
    if os.path.exists(o + '/out'): raise SystemExit(o + '/out exists: already run')
    r = open(P + '/rimpic/run.sh').read(); x = 'one 1-ours-one 0..1 && one 2-live 0..16 && one 3-ours 0..16 && echo "ALL THREE"'
    if 'genrimpic.py read' not in r or r.count('D=$PVRSP/rimpic;') != 1 or r.count(x) != 1 or r.count('three submits of ours') != 1: raise SystemExit("run.sh: not rimpic's")
    r = r.replace(x, 'one 1-live-one 0..1 && one 2-ours-one 0..1 && one 3-live 0..16 && one 4-ours 0..16 && echo "ALL FOUR"').replace('three submits of ours', 'four submits of ours')
    r = r.replace('genrimpic', 'genedrpic').replace('rimpic', 'edrpic'); open(o + '/run.sh', 'w').write(r); shutil.copy2(os.path.abspath(__file__), o); commit = open(o + '/COMMIT').read().strip(); st = open(o + '/STATE.txt').read().strip()
    out = [P + x for x in ('/ios3pm/pm4/tri.cmd', '/ios3pm/pm4/tri_va.bin', '/hybrid/sources/dark.sh')]; names = out + sorted(os.path.join(a, x) for a, _, l in os.walk(o) for x in l if x not in ('pred.txt', 'pred.sha256', 'README.txt') and '__pycache__' not in a); open(o + '/README.txt', 'w').write(README % {'commit': commit})
    open(o + '/pred.txt', 'w').write(PRED % {'table': ''.join('  ' + l for l in open(o + '/table.txt')).rstrip('\n'), 'commit': commit, 'state': '\n'.join('  ' + l for l in st.split('\n')), 'files': '\n'.join('%s  %s' % (sha(x), os.path.relpath(x, o)) for x in names)}); open(o + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(o + '/pred.txt')); print(open(o + '/pred.sha256').read().strip())


def read(o):
    if open(o + '/pred.sha256').read().split()[0] != sha(o + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    D = load(o); before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); cell = lambda d: np.s_[d[1]:d[1] + d[3], d[0]:d[0] + d[2]]; whole = model(o, D); one = model(o, D[:1]); got = {}
    for j in JOBS:
        p = '%s/out/%s/' % (o, j)
        if not os.path.exists(p + 'picture.bgra'): print('%s: %s' % (j, 'NO PICTURE' if os.path.exists(p + 'log.txt') else 'not run')); return 1
        a = np.frombuffer(open(p + 'picture.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); got[j] = a; fence = 'RESULT fence Signalled' in open(p + 'log.txt').read()
        far = lambda b: np.abs(a.astype(int) - b.astype(int)).max(-1); changed = int((a != before).any(-1).sum()); c0 = cell(D[0]); same = lambda k: int((a[c0] != got[k][c0]).any(-1).sum()); none = '' if changed else ': NOTHING IS DRAWN'
        if 'live' in j:
            L = D[:1] if j == JOBS[0] else D; near = far(one if j == JOBS[0] else whole); cells = np.zeros((H, W), bool)
            for d in L: cells[cell(d)] = True
            out = int((a != before).any(-1)[~cells].sum()); share = [(near[cell(d)] <= 2).mean() for d in L]; first = 0 if j == JOBS[0] else same(JOBS[0]); ok = bool(fence and changed and out == 0 and first == 0 and (near[cells] <= 2).mean() >= .8)
            print('%s: %s: fence %s, %d pixels changed%s, %d of them outside of the cells; in the cells %.2f %% are within 2 of the model (the worst draw: %.2f %%), %.2f %% are it, at most %d off%s' % (j, 'REFERENCE' if ok else 'ENDS HERE', fence, changed, none, out, 100 * (near[cells] <= 2).mean(), 100 * min(share), 100 * (near[cells] == 0).mean(), near[cells].max(), '' if j == JOBS[0] else "; %d pixels of the first cell are not %s's" % (first, JOBS[0])))
        elif j == JOBS[1]:
            x = far(got[JOBS[0]]); ok = bool(fence and changed and x.max() <= 1); print("%s: %s: fence %s, %d pixels changed%s; %d differ from iOS's, by at most %d" % (j, 'GOES ON' if ok else 'ENDS HERE', fence, changed, none, (x > 0).sum(), x.max()))
        else:
            x = np.abs(a.astype(int) - got[JOBS[2]].astype(int)); m = x.max(-1); first = int((got[JOBS[1]][c0] != got[JOBS[2]][c0]).any(-1).sum()); ok = fence and not x.any() and first == 0
            print("%s: %s: fence %s, %d pixels differ from iOS's, by at most %d; in alpha %d; in the draws %s; in the first cell of %s %d" % (j, 'PASSED' if ok else 'FAILED', fence, (m > 0).sum(), m.max(), (x[..., 3] > 0).sum(), {d[6]: n for d in D if (n := int((m[cell(d)] > 0).sum()))} or 'none', JOBS[1], first))
        if not ok: print('what follows must not run'); return 1
    print('PROVEN for these draws'); return 0


def test(o):
    """the reader must say what is so, for results made up here"""
    import contextlib, io, tempfile
    t = tempfile.mkdtemp(); [shutil.copy2(os.path.join(o, x), t) for x in ('pred.txt', 'pred.sha256', 'before.bgra', 'blocks.bin', 'tables.bin', 'noises.bin', 'draws.txt')]; D = load(o); before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); live, one = model(o, D), model(o, D[:1]); ok = []; stop = 'what follows must not run'
    rnd = np.random.RandomState(2); good = 'RESULT fence Signalled'; late = 'RESULT fence TimedOut'; cell = np.s_[6:6 + CH, 4:4 + CW]
    def alone(a): b = before.copy(); b[cell] = a[cell]; return b
    def bit(a, at, c=0, by=1): b = a.copy(); b[at][c] ^= by; return b
    def some(a, share, by): b = a.copy(); z = rnd.rand(H, W) < share; z &= (live != before).any(-1); b[z, 1] ^= by; return b
    def case(name, want, pics, fence=good, at=0):
        shutil.rmtree(t + '/out', ignore_errors=True)
        for n, (j, a) in enumerate(zip(JOBS, pics)):
            os.makedirs('%s/out/%s' % (t, j)); open('%s/out/%s/log.txt' % (t, j), 'w').write((fence if n >= at else good) + '\n')
            if a is not None: open('%s/out/%s/picture.bgra' % (t, j), 'wb').write(a.tobytes())
        s = io.StringIO()
        with contextlib.redirect_stdout(s): e = read(t)
        l = s.getvalue().strip().split('\n'); said = [x.split(':')[0] for x in l if ': fence' in x]; right = l[-1].startswith(want) and (e == 0) == want.startswith('PROVEN') and (want != stop or said == list(JOBS[:at + 1])); ok.append(right); print('%-88s %s: %s' % (name, 'as it must be' if right else 'WRONG', ' | '.join(l)[-120:]))
    near = some(live, .4, 1); fine = model(o, D, rounds=0)
    case('all as the model', 'PROVEN', (one, one, live, live)); case('nothing run', JOBS[0] + ': not run', ()); case('iOS one step off the model in 40 of 100, ours the same', 'PROVEN', (alone(near), alone(near), near, near)); case('iOS without a rounding, ours the same', 'PROVEN', (alone(fine), alone(fine), fine, fine))
    case('iOS draws nothing', stop, (before, before, live, live)); case('iOS draws, ours nothing', stop, (one, before, live, live), good, 1); case('ours alone 2 steps off in one pixel', stop, (one, bit(one, (50, 50), 0, 2), live, live), good, 1); case('ours alone one step off, and then the whole right', stop, (one, bit(one, (50, 50)), live, live), good, 3)
    case('one bit in ours', stop, (one, one, live, bit(live, (50, 50))), good, 3); case('one bit in the alpha of ours', stop, (one, one, live, bit(live, (50, 500), 3)), good, 3); case('one bit in ours outside of the cells', stop, (one, one, live, bit(live, (0, 0))), good, 3); case('one bit in iOS outside of the cells', stop, (one, one, bit(live, (0, 0)), live), good, 2)
    case('iOS sixteen steps off in 40 of 100', stop, (one, one, some(live, .4, 16), live), good, 2); case('iOS with the tables exchanged', stop, (one, one, model(o, D, tables=1), live), good, 2); case('ours with the tables exchanged', stop, (one, one, live, model(o, D, tables=1)), good, 3); case('ours with noise on black', stop, (one, one, live, model(o, D, black=0)), good, 3); case('the first cell of the 16 another than alone', stop, (one, one, bit(live, (50, 50)), live), good, 2)
    for n in range(4): case('no fence in the %d.' % (n + 1), stop, (one, one, live, live), late, n)
    case('the last missing', JOBS[3] + ': NO PICTURE', (one, one, live, None)); shutil.rmtree(t)
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(table=table, bar=bar, read=read, test=test)
    if len(A) != (3 if A[:1] == ['table'] else 2) or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1]), *A[2:]))
