#!/usr/bin/env python3
"""twopic: two of iOS's fragment programs that sample one texture, 571d28 (a: a coordinate kept inside of a rectangle, a bias, two colours) and 35d78b (b: a bias, times a half, alpha 1), by our programs beside iOS's own live ones.
usage: gentwopic.py table DIR      DIR/a.txt, b.txt (the draws), a.bin, b.bin (512 bytes a draw: buffer 1 at 0, buffer 2 at 256), textures.bin, before.bgra (780x1740) and table.txt
       gentwopic.py bar DIR        DIR/pred.txt, pred.sha256, README.txt and run.sh, when DIR has jobs/, ui_replay, COMMIT and STATE.txt from their maker (platform/src/uiown.rs)
       gentwopic.py read DIR       the bar       gentwopic.py test DIR      the reader's test, with made-up results
Both programs write every pixel of a draw anew, so two draws alike but for one number can be held against each other in iOS's own picture: PAIRS."""
import hashlib, os, shutil, struct, sys
import numpy as np
P = os.environ['PVRSP']; W, H = 780, 1740; CW, CH, GX, GY = 372, 200, 392, 216; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()
JOBS = ('a1-live', 'a2-ours-one', 'a3-ours', 'b1-live', 'b2-ours-one', 'b3-ours'); NAMES = {'a': '571d28', 'b': '35d78b'}
# textures: width, height, levels, bytes a texel. 0: every level a noise of its own, so that another level is another picture; 1 and 2: as large as iOS's in the recorded passes of 571d28, BGRA8 and RGBA16F
TEX = [(224, 112, 4, 4), (42, 46, 1, 4), (42, 46, 1, 8)]; R0 = (.12, .2, .83, .74); IOS = (.5 / 42, .5 / 46, 41.5 / 42, 44.5 / 46)
# a: (bias, rectangle, texture, sampler (0 iOS's trilinear, 1 iOS's without levels), texels a pixel, what for); the first is the one sent alone
A = [(.5, R0, 0, 0, 1.6, 'bias'), (0., R0, 0, 0, 1.6, 'bias'), (1., R0, 0, 0, 1.6, 'bias'), (1.5, R0, 0, 0, 1.6, 'bias'), (2., R0, 0, 0, 1.6, 'bias'), (-1., R0, 0, 0, 1.6, 'bias'), (.5, (.27, .2, .83, .74), 0, 0, 1.6, 'left edge'), (.5, (.12, .36, .83, .74), 0, 0, 1.6, 'upper edge'),
     (.5, (.12, .2, .66, .74), 0, 0, 1.6, 'right edge'), (.5, (.12, .2, .83, .61), 0, 0, 1.6, 'lower edge'), (.75, (.31, .07, .94, .52), 0, 0, 2.3, 'other numbers'), (-.5, (.05, .4, .58, .97), 0, 0, 3.1, 'other numbers'), (.25, (0., 0., 1., 1.), 0, 0, 1.1, 'the whole texture'), (0., IOS, 1, 1, .62, "iOS's rectangle, as recorded"),
     (0., IOS, 2, 1, .62, "the same, RGBA16F"), (1.25, (.4, .1, .45, .9), 0, 0, 1.9, 'a narrow rectangle')]
# b: (bias, half, flag, texture, sampler, texels a pixel, what for)
B = [(.5, .9213867, 0, 0, 0, 1.6, 'half'), (.5, 1., 0, 0, 0, 1.6, 'half and bias'), (.5, .5, 0, 0, 0, 1.6, 'half'), (.5, .25, 0, 0, 0, 1.6, 'half'), (.5, 1.0859375, 0, 0, 0, 1.6, 'half'), (.5, 2., 0, 0, 0, 1.6, 'half, most colours over 1'), (0., 1., 0, 0, 0, 1.6, 'bias'), (1., 1., 0, 0, 0, 1.6, 'bias'),
     (1.5, 1., 0, 0, 0, 1.6, 'bias'), (2., 1., 0, 0, 0, 1.6, 'bias'), (-1., 1., 0, 0, 0, 1.6, 'bias'), (.5, .9213867, 1, 0, 0, 1.6, 'the flag: nothing may change'), (.75, .3333, 1, 0, 0, 2.3, 'other numbers'), (0., .9213867, 0, 1, 1, .62, "without a bias, a texture of iOS's size"), (0., .9213867, 1, 2, 1, .62, 'the same, RGBA16F'), (-.5, .77, 0, 0, 0, 3.1, 'other numbers')]
# (program, draw, draw, the one number they differ in)
PAIRS = [('a', i, j, 'the bias, %g and %g' % (A[i][0], A[j][0])) for i, j in ((5, 1), (1, 0), (0, 2), (2, 3), (3, 4))] + [('a', 0, j, 'the ' + A[j][5]) for j in (6, 7, 8, 9)] + [('b', i, j, 'the bias, %g and %g' % (B[i][0], B[j][0])) for i, j in ((10, 6), (6, 1), (1, 7), (7, 8), (8, 9))] + [('b', i, j, 'the half, %.4g and %.4g' % (B[i][1], B[j][1])) for i, j in ((3, 2), (2, 0), (0, 1), (1, 4), (4, 5))]


def rows(k):
    w, h, l, b = TEX[k]; return [(max(w >> i, 1), max(h >> i, 1)) for i in range(l)]


def table(o):
    os.makedirs(o, exist_ok=True); rnd = np.random.RandomState(20261227); t = b''
    for k, (w, h, l, b) in enumerate(TEX):
        for x, y in rows(k): t += (rnd.randint(0, 256, (y, x, 4)).astype(np.uint8) if b == 4 else rnd.rand(y, x, 4).astype('<f2')).tobytes()
    open(o + '/textures.bin', 'wb').write(t); open(o + '/before.bgra', 'wb').write(rnd.randint(0, 256, (H, W, 4)).astype(np.uint8).tobytes())
    for n, L in (('a', A), ('b', B)):
        s, bin_ = '', b''
        for i, x in enumerate(L):
            # every other word of the two buffers is a number too, and a wrong one: small, positive, not the one that is asked
            one, two = bytearray(rnd.uniform(.02, .98, 64).astype('<f4').tobytes()), bytearray(rnd.uniform(2.2, 3.4, 64).astype('<f4').tobytes()); struct.pack_into('<f', two, 0, x[0])
            if n == 'a': struct.pack_into('<4f', one, 192, *x[1]); tex, smp, scale = x[2:5]
            else: struct.pack_into('<e', one, 148, x[1]); one[152] = 0xfe | x[2] if i % 2 else x[2]; tex, smp, scale = x[3:6]
            w, h = TEX[tex][:2]; du, dv = scale * CW / w, scale * CH / h; u, v = .5 - du / 2, .5 - dv / 2
            s += ' '.join(map(str, (4 + GX * (i % 2), 6 + GY * (i // 2), CW, CH, *(struct.pack('>f', z).hex() for z in (u, v, u + du, v + dv)), tex, smp, i))) + '\n'; bin_ += bytes(one) + bytes(two)
        open('%s/%s.txt' % (o, n), 'w').write(s); open('%s/%s.bin' % (o, n), 'wb').write(bin_)
    say = []
    for n, L in (('a', A), ('b', B)):
        say.append('%s, %s: ' % (n, NAMES[n]) + ('bias, rectangle, texture, sampler, texels a pixel' if n == 'a' else 'bias, half, flag, texture, sampler, texels a pixel')); say += ['  %2d: %s  %s' % (i, ' '.join(str(tuple(z) if isinstance(z, tuple) else z) for z in x[:-1]), x[-1]) for i, x in enumerate(L)]
    m = {n: model(o, n) for n in 'ab'}; say.append('the pairs, and in how many of their %d pixels they differ by a simple model of a sampler (which decides nothing):' % (CW * CH)); say += ['  %s %2d and %2d, %-28s %6d' % (n, i, j, what + ':', differ(m[n], o, n, i, j)) for n, i, j, what in PAIRS]
    open(o + '/table.txt', 'w').write('\n'.join(say) + '\n'); print('\n'.join(say))


def load(o, n): return [(*(int(x) for x in l[:4]), *(struct.unpack('>f', bytes.fromhex(z))[0] for z in l[4:8]), *(int(x) for x in l[8:])) for l in (q.split() for q in open('%s/%s.txt' % (o, n)))]
def cell(d): return np.s_[d[1]:d[1] + d[3], d[0]:d[0] + d[2]]
def differ(a, o, n, i, j): D = load(o, n); return int((a[cell(D[i])] != a[cell(D[j])]).any(-1).sum())


def model(o, n, bias_at=0, rect_at=192, half_at=148, only=None):
    """a plain trilinear sampler, for the made-up cases and the table alone: how the GPU finds its level is not known to the last bit"""
    t = open(o + '/textures.bin', 'rb').read(); T, at = [], 0
    for k, (w, h, l, b) in enumerate(TEX):
        L = []
        for x, y in rows(k): z = np.frombuffer(t, '<f2' if b == 8 else np.uint8, x * y * 4, at).reshape(y, x, 4).astype(float); L.append(z if b == 8 else z[..., [2, 1, 0, 3]] / 255.); at += x * y * b
        T.append(L)
    out = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4).copy(); Q = open('%s/%s.bin' % (o, n), 'rb').read()
    for X, Y, w, h, u0, v0, u1, v1, tex, smp, k in load(o, n):
        if only is not None and k != only: continue
        one, two = Q[512 * k:512 * k + 256], Q[512 * k + 256:512 * k + 512]; bias, = struct.unpack_from('<f', two, bias_at); u, v = np.meshgrid(u0 + (u1 - u0) * (np.arange(w) + .5) / w, v0 + (v1 - v0) * (np.arange(h) + .5) / h); ru, rv = (u1 - u0) / w, (v1 - v0) / h
        if n == 'a': a, b, c, d = struct.unpack_from('<4f', one, rect_at); ru, rv = np.where((u > a) & (u < c), ru, 0), np.where((v > b) & (v < d), rv, 0); u, v = np.minimum(np.maximum(u, a), c), np.minimum(np.maximum(v, b), d)
        tw, th, levels, _ = TEX[tex]; lod = np.clip(np.log2(np.maximum(np.maximum(ru * tw, rv * th), 1e-6)) + bias, 0, levels - 1) * np.ones_like(u) if not smp else np.zeros_like(u); s = np.zeros((h, w, 4))
        for l, z in enumerate(T[tex]):
            y_, x_ = z.shape[:2]; px, py = u * x_ - .5, v * y_ - .5; i, j = np.floor(px), np.floor(py); fx, fy = (px - i)[..., None], (py - j)[..., None]; g = lambda p, q: z[np.clip(q, 0, y_ - 1).astype(int), np.clip(p, 0, x_ - 1).astype(int)]
            s += np.maximum(0, 1 - np.abs(lod - l))[..., None] * ((g(i, j) * (1 - fx) + g(i + 1, j) * fx) * (1 - fy) + (g(i, j + 1) * (1 - fx) + g(i + 1, j + 1) * fx) * fy)
        if n == 'b': hf, = struct.unpack_from('<e', one, half_at); s[..., :3] *= hf; s[..., 3] = 1
        out[Y:Y + h, X:X + w] = np.floor(np.clip(np.nan_to_num(s), 0, 1) * 255 + .5).astype(np.uint8)[..., [2, 1, 0, 3]]
    return out


PRED = """Frozen before the run. What is asked, for two of iOS's programs: does OUR program draw what iOS's OWN live program draws?
  a  571d28 (pipeline 1bbbfbe2, 1.02 %% of the fragment binds): a coordinate kept inside of a rectangle, one sample with a bias, handed on; two colours. Our sixteen words are the vendor's own compile of the same function (learn7 f_t2_cl_id). Not to be seen in iOS's
     live program: out of which bytes it has the rectangle (ours: 192 to 207 of buffer 1) and the bias (ours: 0 of buffer 2). In the eight recorded passes that were read the bias is 0, so a run beside iOS would not show its place.
  b  35d78b (pipeline f9a369e3, 0.99 %%): one sample with a bias (byte 0 of buffer 2), its colours times a half (byte 148 of buffer 1), alpha 1. Both programs, iOS's and ours, are word for word those of e711c31e, which is on the list of uiown-seen.txt but was not drawn by us
     in any run that was read. A flag (byte 152) chooses in iOS's module between the texel and the texel times 1.0: neither program asks for it.
WHY THE NUMBERS SHOW: both programs write each pixel of a draw anew, so what lay below does not count, and draws that are alike but for ONE number can be held against each other in iOS's OWN picture. The texture has four levels, each a noise of its own; the sampler is
iOS's own trilinear entry (fe000fff 0012551f, out of all1's recorded arrays). Every other word of the two buffers is a number as well, and a wrong one.
THE PASSES: 780x1740 BGRA8, loaded with noise, 16 draws of 372x200 pixels that do not touch; each quad ends where its cell does, with its own coordinates (the mistake of rimpic; a reader of its own took them out of the finished jobs).

SIX SUBMITS OF OURS, in this order, each once, each in a process of its own (ui_replay --draws). iOS's 16 draws go first; one of iOS's alone, as in lumapic, would say nothing more.
  a1-live      iOS's program, 16 draws.   REFERENCE if the fence came in time, no pixel outside of the draws changed, at least 90 %% of the pixels of every draw did, and the two draws of every pair below differ in at least 1 %% of their pixels. If a pair does not, the run
               says nothing about that number, and ends.
  a2-ours-one  draw 0 alone, our program.  GOES ON if the fence came in time, no pixel outside of the draw changed, and in it none is more than 1 step from a1-live's.
  a3-ours      our program, 16 draws.     PASSED: every one of the 1,357,200 pixels is a1-live's, bit for bit, and draw 0 of a2-ours-one too.
  b1-live, b2-ours-one, b3-ours           the same for b.
571d28 is PROVEN for these draws if a3-ours PASSED, 35d78b if b3-ours PASSED, each by itself. The first that is not as it must be ends the run, for both; so does a late or bad fence, a hang, a reboot, a lost phone. Nothing is run a second time.
WHAT IS SHOWN THEN: the bias at 10 values in a and 8 in b, 0 among them; the rectangle with each of its edges moved by itself, and 5 others; the half at 8 values. Not shown: turns, and iOS's own passes.

THE DRAWS AND THE PAIRS:
%(table)s
WHAT THE JOBS ARE: made from the phone's own cache of iOS's pipelines by the maker in platform/src/uiown.rs (%(commit)s), each through every check a job of ours passes before a kick and through what ui_replay asks, and read back: each draw starts the program it should.
%(state)s
EXPECTED: all six as they should be.

WHAT IS RUN:
%(files)s
The reader that decides is gentwopic.py in this folder.
"""
README = """twopic: two of iOS's fragment programs, 571d28 (1.02 %% of the fragment binds) and 35d78b (0.99 %%), by OUR programs beside iOS's live ones. NOT run. The bar is pred.txt; read it first.
Written by pvr/sh/gentwopic.py; the jobs by the maker in platform/src/uiown.rs (%(commit)s).
WHAT IT SUBMITS: SIX GPU SUBMITS OF OURS by our own driver, none by the vendor's, each in a process of its own through ui_replay --draws, iOS off, no retry:
  a1-live      571d28: 16 draws with iOS's own program, the reference.        b1-live      35d78b: the same.
  a2-ours-one  the first of them alone with ours.                             b2-ours-one
  a3-ours      all 16 with ours.                                              b3-ours
The programs are of kinds that have drawn beside iOS (a sample with a bias, a clamp, a product); new for ours is a bias other than 0 over a texture with levels.
TIME LIMITS: a fence later than 5 ms after the kick, or later than 20 ms with the kick itself, counts as a hang; the program waits for it 1 s at most, and the process has 20 s. run.sh ends at the first late or bad fence, at any exit of the kicker but 0, and at the first picture that is not as
the bar says. About a minute in all.
IT NEEDS THE USER'S YES before it runs. run.sh looks for a dark screen before each job (hybrid/sources/dark.sh). Recordings and iOS's programs are in the jobs: this folder never goes into git.
RUN (coordinator only, iOS off, the phone LOCKED):  sh $PVRSP/twopic/run.sh     it takes the phone's lock itself, moves PHONE-STOP aside and back.
THE BAR, any time after:  python3 $PVRSP/twopic/gentwopic.py read $PVRSP/twopic
"""


def bar(o):
    if os.path.exists(o + '/out'): raise SystemExit(o + '/out exists: already run')
    r = open(P + '/rimpic/run.sh').read(); x = 'one 1-ours-one 0..1 && one 2-live 0..16 && one 3-ours 0..16 && echo "ALL THREE"'
    if 'genrimpic.py read' not in r or r.count('D=$PVRSP/rimpic;') != 1 or r.count(x) != 1 or r.count('three submits of ours') != 1: raise SystemExit("run.sh: not rimpic's")
    r = r.replace(x, ' && '.join('one %s 0..%d' % (j, 1 if 'one' in j else 16) for j in JOBS) + ' && echo "ALL SIX"').replace('three submits of ours', 'six submits of ours').replace('genrimpic', 'gentwopic').replace('rimpic', 'twopic')
    open(o + '/run.sh', 'w').write(r); shutil.copy2(os.path.abspath(__file__), o); commit = open(o + '/COMMIT').read().strip(); st = open(o + '/STATE.txt').read().strip()
    out = [P + x for x in ('/ios3pm/pm4/tri.cmd', '/ios3pm/pm4/tri_va.bin', '/hybrid/sources/dark.sh')]; names = out + sorted(os.path.join(a, x) for a, _, l in os.walk(o) for x in l if x not in ('pred.txt', 'pred.sha256', 'README.txt') and '__pycache__' not in a); open(o + '/README.txt', 'w').write(README % {'commit': commit})
    open(o + '/pred.txt', 'w').write(PRED % {'table': ''.join('  ' + l for l in open(o + '/table.txt')).rstrip('\n'), 'commit': commit, 'state': '\n'.join('  ' + l for l in st.split('\n')), 'files': '\n'.join('%s  %s' % (sha(x), os.path.relpath(x, o)) for x in names)}); open(o + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(o + '/pred.txt')); print(open(o + '/pred.sha256').read().strip())


def read(o):
    if open(o + '/pred.sha256').read().split()[0] != sha(o + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); got = {}
    for j in JOBS:
        p = '%s/out/%s/' % (o, j); n = j[0]; D = load(o, n); live, one = n + '1-live', n + '2-ours-one'
        if not os.path.exists(p + 'picture.bgra'): print('%s: %s' % (j, 'NO PICTURE' if os.path.exists(p + 'log.txt') else 'not run')); return 1
        a = np.frombuffer(open(p + 'picture.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); got[j] = a; fence = 'RESULT fence Signalled' in open(p + 'log.txt').read(); new = (a != before).any(-1); cells = np.zeros((H, W), bool)
        for d in D[:1] if j == one else D: cells[cell(d)] = True
        out = int(new[~cells].sum())
        if j == live:
            least = min(new[cell(d)].mean() for d in D); q = [(differ(a, o, n, x, y) / (CW * CH), x, y, what) for m, x, y, what in PAIRS if m == n]; dull = [z for z in q if z[0] < .01]; ok = bool(fence and out == 0 and least >= .9 and not dull)
            print('%s: %s: fence %s, %d pixels changed, %d of them outside of the draws, at least %.1f %% of each draw; the pair that differs least: %s, %.1f %%%s' % (j, 'REFERENCE' if ok else 'ENDS HERE', fence, new.sum(), out, 100 * least, min(q)[3], 100 * min(q)[0], ''.join('; SAYS NOTHING about ' + z[3] for z in dull)))
            if n == 'b': print("   the flag: draws 0 and 11 differ in %d pixels of iOS's own picture" % differ(a, o, n, 0, 11))
        elif j == one:
            x = np.abs(a[cell(D[0])].astype(int) - got[live][cell(D[0])].astype(int)); ok = bool(fence and out == 0 and new.any() and x.max() <= 1); print("%s: %s: fence %s, %d pixels changed, %d of them outside of the draw; %d differ from iOS's, by at most %d" % (j, 'GOES ON' if ok else 'ENDS HERE', fence, new.sum(), out, (x.max(-1) > 0).sum(), x.max()))
        else:
            x = np.abs(a.astype(int) - got[live].astype(int)).max(-1); first = int((got[one][cell(D[0])] != got[live][cell(D[0])]).any(-1).sum()); ok = fence and not x.any() and first == 0
            print("%s: %s: fence %s, %d pixels differ from iOS's, by at most %d, in the draws %s; in the draw sent alone %d" % (j, 'PASSED' if ok else 'FAILED', fence, (x > 0).sum(), x.max(), {d[-1]: k for d in D if (k := int((x[cell(d)] > 0).sum()))} or 'none', first))
            if ok: print('%s is PROVEN for these draws' % NAMES[n])
        if not ok: print('what follows must not run'); return 1
    return 0


def test(o):
    """the reader must say what is so, for results made up here"""
    import contextlib, io, tempfile
    t = tempfile.mkdtemp(); [shutil.copy2(os.path.join(o, x), t) for x in ('pred.txt', 'pred.sha256', 'before.bgra', 'a.txt', 'b.txt', 'a.bin', 'b.bin', 'textures.bin')]; before = np.frombuffer(open(o + '/before.bgra', 'rb').read(), np.uint8).reshape(H, W, 4); ok = []; stop = 'what follows must not run'; good, late = 'RESULT fence Signalled', 'RESULT fence TimedOut'
    a, b = model(o, 'a'), model(o, 'b'); D = {n: load(o, n) for n in 'ab'}
    def alone(x, n): z = before.copy(); c = cell(D[n][0]); z[c] = x[c]; return z
    def bit(x, at, by=1): z = x.copy(); z[at][0] ^= by; return z
    def same(x, n, i, j): z = x.copy(); z[cell(D[n][j])] = z[cell(D[n][i])]; return z
    right = [a, alone(a, 'a'), a, b, alone(b, 'b'), b]
    def case(name, want, change=None, fence=good, at=0):
        shutil.rmtree(t + '/out', ignore_errors=True); pics = list(right)
        for k, x in (change or {}).items(): pics[k] = x
        for n, (j, x) in enumerate(zip(JOBS, pics)):
            os.makedirs('%s/out/%s' % (t, j)); open('%s/out/%s/log.txt' % (t, j), 'w').write((fence if n >= at else good) + '\n')
            if x is not None: open('%s/out/%s/picture.bgra' % (t, j), 'wb').write(x.tobytes())
        s = io.StringIO()
        with contextlib.redirect_stdout(s): e = read(t)
        l = s.getvalue().strip().split('\n'); said = [x.split(':')[0] for x in l if ': fence' in x]; proven = [x.split()[0] for x in l if x.endswith('PROVEN for these draws')]; fine = (e == 0 and proven == ['571d28', '35d78b']) if want == 'both' else l[-1] == stop and e == 1 and said == list(JOBS[:want + 1]) and proven == (['571d28'] if want > 2 else []) if isinstance(want, int) else l[-1] == want
        ok.append(fine); print('%-86s %s: %s' % (name, 'as it must be' if fine else 'WRONG', ' | '.join(l)[-120:]))
    c = lambda n, i: (D[n][i][1] + 50, D[n][i][0] + 60)
    case('all as they should be', 'both'); case('iOS draws nothing', 0, {0: before}); case('one bit of iOS outside of the draws', 0, {0: bit(a, (0, 0))}); case("one draw of iOS's changes nothing", 0, {0: (lambda z: (z.__setitem__(cell(D['a'][3]), before[cell(D['a'][3])]), z)[1])(a.copy())})
    for n, i, j, what in PAIRS: case('%s: a pair of iOS\'s alike: %s' % (n, what), 0 if n == 'a' else 3, {0 if n == 'a' else 3: same(a if n == 'a' else b, n, i, j)})
    case('a: ours alone nothing', 1, {1: before}); case('a: ours alone 2 steps off', 1, {1: bit(alone(a, 'a'), c('a', 0), 2)}); case('a: ours alone one step off, then all right', 2, {1: bit(alone(a, 'a'), c('a', 0))}); case('a: one bit in ours', 2, {2: bit(a, c('a', 9))}); case('a: the bias out of the next word', 2, {2: model(o, 'a', bias_at=4)}); case('a: the rectangle out of the next word', 2, {2: model(o, 'a', rect_at=196)})
    case('b: ours alone nothing', 4, {4: before}); case('b: one bit in ours', 5, {5: bit(b, c('b', 14))}); case('b: the bias out of the next word', 5, {5: model(o, 'b', bias_at=4)}); case('b: the half out of the next half', 5, {5: model(o, 'b', half_at=150)})
    for n in range(6): case('no fence in the %d.' % (n + 1), n, None, late, n)
    case('the last missing', JOBS[5] + ': NO PICTURE', {5: None}); shutil.rmtree(t)
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


if __name__ == '__main__':
    A_ = sys.argv[1:]; F = dict(table=table, bar=bar, read=read, test=test)
    if len(A_) != 2 or A_[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A_[0]](os.path.abspath(A_[1])))
