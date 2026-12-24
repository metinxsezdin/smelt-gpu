#!/usr/bin/env python3
"""blurpic: iOS's variable_blur_downsample (8b2161) drawn by our own program (compiler/src/blurfrag.rs) beside iOS's live one, in a recorded pass of iOS's chain that came out EQUAL on the phone (lodpic2's 3-asks1).
usage: genblurpic.py table DIR        DIR/noise.bgra (224x112, rows of 896 bytes, a colour of its own in every pixel) and DIR/table.txt (how many pixels each mistake would change, by the model)
       genblurpic.py bar DIR          DIR/pred.txt, pred.sha256, README.txt and run.sh, when DIR has jobs/ (1-ours-recorded, 2-live-noise, 3-ours-noise), ui_replay, COMMIT and PASS.txt from their maker
       genblurpic.py read DIR         the bar       genblurpic.py test DIR         the reader's test, with made-up results in a folder of its own"""
import hashlib, os, struct, sys
import numpy as np
P = os.environ['PVRSP']; f, h = np.float32, np.float16; W, H, w, hh = 224, 112, 112, 56; IMAGE = 0xf040010040                            # the job's only image entry: words 2 and 3 have the address, 40 bits
sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); half = lambda x: x.astype(h).astype(f); d = lambda x: x.astype(np.float64)
K = np.array([-3.920676, -1.960085, 1.960085, 3.920676], f); TAPS = [(-2, 0), (-1, -1), (-1, 0), (-1, 1), (0, -2), (0, -1), (0, 0), (0, 1), (0, 2), (1, -1), (1, 0), (1, 1), (2, 0)]
RING = {'N': (6, 3, 8, 11), 'M': (7,), 'B': (4, 2, 10, 12), 'D': (5, 1, 9, 13)}; WT = {'N': f(h(.09020996)), 'M': f(.10546875), 'B': f(h(.077087402)), 'D': f(h(.056335449))}
JOBS = ('2-live-noise', '1-ours-recorded', '3-ours-noise')                         # in the order they run


def step(k, s, uv, one):
    if k == 0: return uv
    c = K[{-2: 0, -1: 1, 1: 2, 2: 3}[k]]; return (d(c) * d(s) + d(uv)).astype(f) if one else (uv + f(c * s)).astype(f)


def sample(T, x, y):
    """linear, nothing outside; 8 bits of place between two texels and 12 bits of result: a model"""
    fx, fy = (np.floor((d(z) * n - .5) * 256 + .5) / 256 for z, n in ((x, W), (y, H))); x0, y0 = np.floor(fx).astype(int), np.floor(fy).astype(int); a, b = ((fx - x0) * 256)[..., None], ((fy - y0) * 256)[..., None]
    g = lambda i, j: np.where(((i >= 0) & (i < W) & (j >= 0) & (j < H))[..., None], T[np.clip(j, 0, H - 1), np.clip(i, 0, W - 1)], 0)
    v = (g(x0, y0) * (256 - a) * (256 - b) + g(x0 + 1, y0) * a * (256 - b) + g(x0, y0 + 1) * (256 - a) * b + g(x0 + 1, y0 + 1) * a * b) / 65536.; return (np.floor(v / 255 * 4095 + .5) / 4095).astype(f)


def model(T, one=True, rounds=True, end='one', ring=RING, size=(f(1 / 224), f(1 / 112)), taps=TAPS):
    T = T.astype(int); v, u = np.meshgrid(((np.arange(hh) + .5) / hh).astype(f), ((np.arange(w) + .5) / w).astype(f), indexing='ij'); t = {i + 1: sample(T, step(a, size[0], u, one), step(b, size[1], v, one)) for i, (a, b) in enumerate(taps)}; R = half if rounds else (lambda x: x); r = {}
    for k, l in ring.items():
        r[k] = t[l[0]]
        for i in l[1:]: r[k] = R(r[k] + t[i])
    C = half((d(r['M']) * WT['M'] + d(half(r['N'] * WT['N']))).astype(f)); D, B = d(r['D']) * WT['D'], d(r['B']) * WT['B']
    o = half(D + B + d(C)) if end == 'one' else half(D + d((B + d(C)).astype(f))) if end == 'f32' else half(half(half(r['B'] * WT['B']) + C) + half(r['D'] * WT['D'])); return (np.clip(o, 0, 1) * f(255) + f(.5)).astype(np.uint8)


def recs(p):
    b = open(p, 'rb').read(); i = 0; L = []
    while i + 24 <= len(b): va, n, _ = struct.unpack_from('<3Q', b, i); L.append((va, b[i + 24:i + 24 + n])); i += 24 + n
    return L
def source(p):
    L = recs(p); find = lambda at, n: next(b[at - va:at - va + n] for va, b in L if va <= at and at - va + n <= len(b)); a, b = struct.unpack('<2I', find(IMAGE + 8, 8))
    return np.frombuffer(find(a | (b & 0xff) << 32, W * H * 4), np.uint8).reshape(H, W, 4)
def words(k):
    t = next(l for l in open(P + '/hybrid/vert/livefrag/matrix.tsv') if l.startswith('8b2161')).rstrip('\n').split('\t')[3] if k == 'live' else open(P + '/hybrid/vert/work/blur.words').read(); return b''.join(struct.pack('<I', int(x, 16)) for x in t.split())


def table(o):
    os.makedirs(o, exist_ok=True); rnd = np.random.RandomState(20261224); T = rnd.randint(0, 256, (H, W, 4)).astype(np.uint8); open(o + '/noise.bgra', 'wb').write(T.tobytes()); R = source(P + '/lodpic2/jobs/3-asks1/tri_va.bin'); say = []
    v = np.frombuffer(open(P + '/lodpic2/jobs/3-asks1/vulkan.bgra', 'rb').read(), np.uint8).reshape(hh, w, 4).astype(int); x = np.abs(model(R).astype(int) - v).max(-1)
    say.append("the model against Vulkan's recorded picture, from the recorded source: %d of %d pixels exact, at most %d off" % ((x == 0).sum(), w * hh, x.max()))
    say.append('texels of the noise with a colour of their own: %d of %d' % (len(np.unique(T.view(np.uint32))), W * H)); turned = [(b, a) for a, b in TAPS]
    for n, t in (('noise', T), ('the recorded picture', R)):
        a = model(t); q = lambda **k: int((model(t, **k) != a).any(-1).sum())
        for what, k in (('corners and outer four exchanged', dict(ring=dict(RING, B=RING['D'], D=RING['B']))), ('the two sizes exchanged', dict(size=(f(1 / 112), f(1 / 224)))), ('x and y of the steps exchanged', dict(taps=turned)), ("rounded as iOS's module writes it", dict(end='module')),
                        ('the sums of a ring not rounded', dict(rounds=False)), ("a ring's texels added in another order", dict(ring={r: (l[0], l[2], l[1], l[3]) if len(l) == 4 else l for r, l in RING.items()})), ('the last step made in two by f32', dict(end='f32')), ("a texel's place made in two steps", dict(one=False))):
            say.append('%-21s %5d of %d pixels change if: %s' % (n, q(**k), w * hh, what))
    open(o + '/table.txt', 'w').write('\n'.join(say) + '\n'); print('\n'.join(say))


PRED = """Frozen before the run. What is asked: does OUR program of iOS's variable_blur_downsample (compiler/src/blurfrag.rs) draw what iOS's OWN live program (8b2161) draws, for a texture that is not XR?
IT IS A PROGRAM THAT NO COMPILER MADE: a captured program of our own shader with eight groups of ours in it, two moves in front and its constants in other registers. On paper it is iOS's calculation with
every rounding. Until this picture says the same it is not proven.

THE PASS: lodpic2's 3-asks1, a recorded pass of iOS's chain, 112x56 out of a plain picture of 224x112, the shader asks for level 1; with iOS's live program it was EQUAL to Vulkan's picture on the phone on
2026-12-24. In the jobs with noise the source's rows are noise.bgra instead, and nothing else is changed. %(pass)s

THREE SUBMITS OF OURS, in this order, each once (the names' numbers are older than the order: iOS's program goes first, for no job has run yet in memory laid out by today's builder):
  2-live-noise      iOS's live program, noise as the source.   THE REFERENCE, if the fence came in time and the model has at least 80 %% of its pixels exactly and all within 2 of 255: that says the noise lay
                                                               where the program read. Else nothing is learned, about our program least of all, and nothing more is sent.
  1-ours-recorded   our program, the recorded source.          PASSED: all 6,272 pixels are Vulkan's recorded ones, bit for bit.
  3-ours-noise      our program, the same noise.               PASSED: all 6,272 pixels are those of 2-live-noise, bit for bit.
PROVEN for these inputs only if 1 and 3 both PASSED. The first that does not pass ends the run; so does a late or bad fence, a hang, a reboot, a lost phone. Nothing is run a second time.

HOW SHARP IT IS, by the model:
%(table)s
WHAT THE PICTURE CANNOT SHOW, known beforehand: whether a texel's place is made in one step or in two, and whether the last step is one group or two by f32: no pixel changes for either. These two rest on the
reader alone (SOLVER-NOTES), and the bar's word "proven" does not cover them.
Nor does it show whether THE LEVEL is right: iOS's program reads it from its buffer, ours is given it in its constants (register 15) by the CPU, and a picture of one level answers any level with the same
texels. That the draw's level stands there (1.0) was read in the jobs, by the maker and by this package's writer, each with a reader of his own.
  Do both ask for it by the same words? NO, by reading: iOS's texture groups have four words and take the level from a register of the program; ours have two and take it from register 15. What is the same:
  both state a level and not a bias (bit 57, set in all 13 groups of each). For ours the rest is known from captures of our own shaders: the level's register is a field that stood with eight values, and in
  the captured program register 15 is filled from byte 0 of its buffer, which is its `lod`; in ours from byte 0 of iOS's buffer 1, which is what iOS's function reads as its level. For iOS's program
  lodpic2 has shown that levels 1 and 2 of a one-level picture are answered; for ours 1-ours-recorded and 3-ours-noise will, for level 1.
Nor: XR textures (the program is never used for one), other sizes, a pass that uilive has made.
EXPECTED: all three as they should be.

WHAT IS RUN:
%(files)s
The reader that decides is genblurpic.py in this folder; `test` there gives it ten made-up results, right ones and wrong ones, and it says of each what is so.
"""


README = """blurpic: iOS's variable_blur_downsample (8b2161, 4.19 %% of the fragment binds) by OUR program beside iOS's live one. NOT run. The bar is pred.txt; read it first. Written by pvr/sh/genblurpic.py;
the jobs by the maker in platform/src/uiown.rs (%(commit)s).
THREE GPU SUBMITS OF OURS, each in a process of its own through ui_replay (without its --compare: that wants pictures
of the whole target; lodpic2 ran these passes so too), iOS off, no retry, the limits of 5 and 20 ms:
  2-live-noise, 1-ours-recorded, 3-ours-noise, in this order     (what each is for: pred.txt). None by the vendor's driver.
run.sh ends at the first that is not as the bar says and at any exit of the kicker but 0, and looks for a dark screen before each job (hybrid/sources/dark.sh).
The recordings and iOS's program are in the jobs: this folder never goes into git.
RUN (coordinator only, iOS off, the phone LOCKED):  sh $PVRSP/blurpic/run.sh     it takes the phone's lock itself, moves PHONE-STOP aside and back.
THE BAR, any time after:  python3 $PVRSP/blurpic/genblurpic.py read $PVRSP/blurpic
WHAT THE PICTURE CANNOT SEE, once more: whether a texel's place is made in one step or in two, and whether the last step is one group or split. By the model no pixel changes for either.
"""
RUN = r"""#!/bin/sh
# run.sh: blurpic once, iOS off, the phone LOCKED and its screen dark: three submits of ours by ui_replay, ended by the first that is not as pred.txt says. After lodpic2's run.sh.
. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh; T=$PVRSP/hybrid/shadow1/tools; export PVRSP ANYLOCK=1 ANDROID_SERIAL=${ANDROID_SERIAL:-$(sh $T/run/serial.sh)}
[ -n "$PHONE_SINGLE" ] || { export PHONE_SINGLE=1; exec /usr/bin/lockf -k "$PVRSP/locks/phone.run" sh "$0" "$@"; }
B=/Users/ecemnurerdem/idroid-build; M=/Users/ecemnurerdem/pixel10-powervr-driver; D=$PVRSP/blurpic; O=$D/out
[ -z "$(ls $O 2>/dev/null)" ] || { echo "NOT RUN: it ran before"; exit 1; }
(cd $D && shasum -a 256 -c pred.sha256 >/dev/null && grep -E '^[0-9a-f]{64}  ' pred.txt | shasum -a 256 -c >/dev/null 2>&1) || { echo "NOT RUN: a frozen file changed"; exit 1; }
sh $T/run/pre.sh >/dev/null || { echo "NOT RUN: the phone is not ready"; exit 1; }
back() { [ -e $B/PHONE-STOP ] || mv $B/PHONE-STOP.aside $B/PHONE-STOP; }; trap back EXIT; trap 'exit 1' INT TERM HUP
mv $B/PHONE-STOP $B/PHONE-STOP.aside || exit 1; export UI_REPLAY=$D/ui_replay; mkdir -p $O
one() { # JOB
  sh $PVRSP/hybrid/sources/dark.sh || { echo "STOP: the screen is lit; $1 is not sent"; return 1; }
  echo "-- $1"; sh $M/pvr/sh/run_replay.sh $O/$1 $D/jobs/$1 > $O/$1.txt 2>&1; r=$?; grep -vE 'pushed|pulled' $O/$1.txt | cut -c1-220 | tail -8; [ $r = 0 ] || { echo "STOP: exit $r"; return 1; }
  python3 $D/genblurpic.py read $D | tee $O/$1.read; grep -qE "^$1: (PASSED|REFERENCE)" $O/$1.read; }
one 2-live-noise && one 1-ours-recorded && one 3-ours-noise && echo "ALL THREE" || echo "THE RUN ENDED EARLY, see README.txt and pred.txt"
echo "uptime $(adb shell 'cut -d. -f1 /proc/uptime')"
"""


def bar(o):
    for j in JOBS:
        L = b''.join(b for _, b in recs('%s/jobs/%s/tri_va.bin' % (o, j))); n = (L.count(words('live')), L.count(words('ours'))); T = source('%s/jobs/%s/tri_va.bin' % (o, j)).tobytes()
        want = open(o + '/noise.bgra', 'rb').read() if 'noise' in j else source(P + '/lodpic2/jobs/3-asks1/tri_va.bin').tobytes(); print('%-16s live program %d, ours %d, the source is the right one %s' % (j, *n, T == want))
        if T != want or not n['ours' in j]: raise SystemExit(j + ': not the job it should be')
    open(o + '/run.sh', 'w').write(RUN); open(o + '/README.txt', 'w').write(README % dict(commit=open(o + '/COMMIT').read().strip()))
    import shutil
    if os.path.abspath(__file__) != o + '/genblurpic.py': shutil.copy2(os.path.abspath(__file__), o + '/genblurpic.py')
    out = [P + x for x in ('/ios3pm/pm4/tri.cmd', '/ios3pm/pm4/tri_va.bin', '/hybrid/sources/dark.sh', '/lodpic2/jobs/3-asks1/vulkan.bgra', '/lodpic2/jobs/3-asks1/tri_va.bin')]
    names = out + sorted(os.path.join(a, x) for a, _, l in os.walk(o) for x in l if x not in ('pred.txt', 'pred.sha256', 'README.txt') and '/out' not in a and '__pycache__' not in a)
    open(o + '/pred.txt', 'w').write(PRED % {'pass': open(o + '/PASS.txt').read().strip(), 'table': ''.join('  %s' % l for l in open(o + '/table.txt')).rstrip('\n'), 'files': '\n'.join('%s  %s' % (sha(x), os.path.relpath(x, o)) for x in names)})
    open(o + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(o + '/pred.txt')); print(open(o + '/pred.sha256').read().strip())


def read(o):
    if open(o + '/pred.sha256').read().split()[0] != sha(o + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    def got(j):
        p = '%s/out/%s/' % (o, j)
        if not os.path.exists(p + 'picture.bgra'): return None, os.path.exists(p + 'log.txt')
        a = np.frombuffer(open(p + 'picture.bgra', 'rb').read(), np.uint8); a = a.reshape(-1, 780, 4)[:hh, :w] if a.size == 780 * 1740 * 4 else a.reshape(hh, w, 4); return a, 'fence Signalled' in open(p + 'log.txt').read()
    rec = np.frombuffer(open(P + '/lodpic2/jobs/3-asks1/vulkan.bgra', 'rb').read(), np.uint8).reshape(hh, w, 4); live = None
    for j in JOBS:
        a, fence = got(j)
        if a is None: print('%s: %s' % (j, 'NO PICTURE' if fence else 'not run')); return 1
        if j == '2-live-noise':
            x = np.abs(a.astype(int) - model(np.frombuffer(open(o + '/noise.bgra', 'rb').read(), np.uint8).reshape(H, W, 4)).astype(int)).max(-1); ok = fence and (x == 0).mean() >= .8 and x.max() <= 2; live = a
            print('%s: %s: fence %s, the model has %d of %d pixels, at most %d off' % (j, 'REFERENCE' if ok else 'NO REFERENCE', fence, (x == 0).sum(), x.size, x.max()))
        else: x = np.abs(a.astype(int) - (rec if 'recorded' in j else live).astype(int)); ok = fence and not x.any(); print('%s: %s: fence %s, %d pixels differ, by at most %d' % (j, 'PASSED' if ok else 'FAILED', fence, x.any(-1).sum(), x.max()))
        if not ok: print('what follows must not run'); return 1
    print('PROVEN for these inputs'); return 0


def test(o):
    """the reader must say what is so, for results made up here: right ones, and each kind of wrong one"""
    import contextlib, io, shutil, tempfile
    t = tempfile.mkdtemp(); [shutil.copy2(os.path.join(o, x), t) for x in ('pred.txt', 'pred.sha256', 'noise.bgra')]; ref = np.frombuffer(open(P + '/lodpic2/jobs/3-asks1/vulkan.bgra', 'rb').read(), np.uint8).reshape(hh, w, 4)
    N = model(np.frombuffer(open(o + '/noise.bgra', 'rb').read(), np.uint8).reshape(H, W, 4)); ok = []
    def case(name, want, pics, fence='RESULT fence Signalled'):
        shutil.rmtree(t + '/out', ignore_errors=True)
        for j, a in zip(JOBS, pics):
            os.makedirs('%s/out/%s' % (t, j)); open('%s/out/%s/log.txt' % (t, j), 'w').write(fence + '\n')
            if a is not None: b = np.full((1740, 780, 4), 7, np.uint8); b[:hh, :w] = a; open('%s/out/%s/picture.bgra' % (t, j), 'wb').write(b.tobytes())
        s = io.StringIO()
        with contextlib.redirect_stdout(s): e = read(t)
        last = s.getvalue().strip().split('\n')[-1]; good = last.startswith(want) and (e == 0) == want.startswith('PROVEN'); ok.append(good); print('%-52s %s: %s' % (name, 'as it must be' if good else 'WRONG', last))
    def bit(a, y=0, x=0, c=0): b = a.copy(); b[y, x, c] ^= 1; return b
    stop = 'what follows must not run'; off = lambda part: np.where(np.random.RandomState(1).rand(hh, w, 1) < part, N ^ 1, N)
    case('all three right', 'PROVEN', (N, ref, N)); case('nothing run', JOBS[0] + ': not run', ()); case('one bit in ours of the recorded', stop, (N, bit(ref, 55, 111, 3), N)); case('one bit in ours of the noise', stop, (N, ref, bit(N, 30, 7, 2)))
    case('ours of the noise off by one everywhere', stop, (N, ref, N ^ 1)); case('noise without noise: the recorded picture', stop, (ref, ref, ref)); case('the last missing', JOBS[2] + ': NO PICTURE', (N, ref, None)); case('no fence', stop, (N, ref, N), 'RESULT fence TimedOut')
    case('live 1 off the model in a tenth, ours the same', 'PROVEN', (off(.1), ref, off(.1))); case('live 1 off the model in half', stop, (off(.5), ref, off(.5))); shutil.rmtree(t)
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(table=table, bar=bar, read=read, test=test)
    if len(A) != 2 or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1])))
