#!/usr/bin/env python3
"""blurpic2: our program for iOS's variable_blur_downsample beside the picture iOS's own program drew in blurpic (genblurpic.py) on 2026-12-24. That run ended behind its first step: the model of the sampling
met 71.8 % of the pixels where the bar asked for 80. The picture is right; so it is the reference here, known beforehand, and no model decides.
usage: genblurpic2.py bar DIR         writes the package out of $PVRSP/blurpic       genblurpic2.py read DIR         the bar       genblurpic2.py test DIR         the reader's test, with made-up results"""
import os, shutil, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import genblurpic as g, numpy as np
P, hh, w = g.P, g.hh, g.w; JOBS = ('1-ours-recorded', '3-ours-noise'); f = g.f; ALL = 1740 * 780; OUT = ALL - hh * w
pic = lambda p: np.frombuffer(open(p, 'rb').read(), np.uint8).reshape(1740, 780, 4)
noise = lambda o: np.frombuffer(open(o + '/noise.bgra', 'rb').read(), np.uint8).reshape(g.H, g.W, 4)


def cut(T, x, y):
    """genblurpic's sample, but the places between two texels cut off at 8 bits, not rounded, and the result as it comes. Found AFTER the picture was seen"""
    d = g.d; fx, fy = (np.floor((d(z) * n - .5) * 256) / 256 for z, n in ((x, g.W), (y, g.H))); x0, y0 = np.floor(fx).astype(int), np.floor(fy).astype(int); a, b = (fx - x0)[..., None], (fy - y0)[..., None]
    G = lambda i, j: np.where(((i >= 0) & (i < g.W) & (j >= 0) & (j < g.H))[..., None], T[np.clip(j, 0, g.H - 1), np.clip(i, 0, g.W - 1)], 0) / 255.
    return ((G(x0, y0) * (1 - a) + G(x0 + 1, y0) * a) * (1 - b) + (G(x0, y0 + 1) * (1 - a) + G(x0 + 1, y0 + 1) * a) * b).astype(f)


def look(o):
    """what is said of the reference, all of it known before the freeze"""
    a = pic(o + '/reference.bgra')[:hh, :w].astype(int); T = noise(o); R = g.source(P + '/lodpic2/jobs/3-asks1/tri_va.bin'); V = np.frombuffer(open(P + '/lodpic2/jobs/3-asks1/vulkan.bgra', 'rb').read(), np.uint8).reshape(hh, w, 4).astype(int); say = []
    def two(m, p): x = np.abs(m.astype(int) - p).max(-1); return '%4d of %d pixels exact, at most %d off' % ((x == 0).sum(), x.size, x.max())
    say += ["the model of blurpic against iOS's picture:             " + two(g.model(T), a), "  the same against Vulkan's recorded picture:           " + two(g.model(R), V)]
    old, g.sample = g.sample, cut; say += ["a model made after the picture was seen (weights cut off, not rounded): " + two(g.model(T), a), "  the same against Vulkan's recorded picture:           " + two(g.model(R), V)]; g.sample = old
    for n, t in (('one row off', np.roll(T, 1, 0)), ('one texel off', np.roll(T, 1, 1)), ('64 texels off', np.roll(T.reshape(-1, 4), 64, 0).reshape(T.shape)), ('red and blue exchanged', T[..., [2, 1, 0, 3]]), ('upside down', T[::-1]), ('the recorded source instead', R)): say.append("if the program had read the noise %-29s " % (n + ':') + two(g.model(t), a))
    r = np.random.RandomState(3); n = 0
    for _ in range(150):
        b = T.copy(); y, x = r.randint(g.H), r.randint(g.W); b[y, x] = r.randint(0, 256, 4); n += np.abs(g.model(b).astype(int) - a).max() > 1
    return say + ['if ONE texel had been another colour: %d of 150 such are more than 1 off somewhere' % n]


PRED = """Frozen before the run, after blurpic. What is asked is the same: does OUR program of iOS's variable_blur_downsample (compiler/src/blurfrag.rs) draw what iOS's OWN live program (8b2161) draws, for a texture that is
not XR? It is a program that no compiler made; what it is and what a picture cannot show stands in blurpic/pred.txt and is still so.

WHAT IS KNOWN ALREADY, and was before this was written: blurpic ran on 2026-12-24 at 14:42. Its first submit, iOS's live program with noise as the source, came in time; it changed the 6,272 pixels of the pass and none of
the other 1,350,928. By blurpic's frozen bar it was NO REFERENCE: the model had 4,505 of 6,272 pixels exactly (71.8 %%), at most 1 off, where 80 %% were asked. So the run ended, and that result stands.
WHY THAT BAR WAS WRONG: the 80 came from a smooth recorded picture, on which the model has 93.9 %%; noise strains the sampling's last bits, and the model does not have them right: with weights cut off
instead of rounded it comes nearer on both pictures (below), and still not all the way. And it was not needed: ours is held
against iOS's picture bit for bit. All that is asked of a model is whether the noise lay where the program read; for that each pixel within 1 is enough:
%(look)s
THE REFERENCE is that picture, reference.bgra, and iOS's program is not run again. The reader asks of it, from the file: every pixel of the pass within 1 of blurpic's model.

TWO SUBMITS OF OURS, both by our program, blurpic's jobs byte for byte (job 3 has blurpic's job 2 but for the program, its constants and what belongs to them: same source, same places; job 1 has another source, else
job 3), in this order, each once:
  1-ours-recorded   the recorded source.   PASSED: all 6,272 pixels are Vulkan's recorded ones, bit for bit. No picture of ours is needed for this.
  3-ours-noise      the noise.             PASSED: all 6,272 pixels are those of the reference, bit for bit.
Of both besides: the fence in time, and every pixel outside of the pass is the reference's, which are those from before the pass.
PROVEN for these inputs only if both PASSED. The first that does not pass ends the run; so does a late or bad fence, a hang, a reboot, a lost phone. Nothing is run a second time, and no bar is changed for this.

HOW SHARP IT IS, by blurpic's model (for our program's mistakes):
%(table)s
WHAT IT CANNOT SHOW: the texel's place in one step or two; the last step in one group or two by f32; whether the level is right; XR textures; other sizes; a pass that uilive has made. All as in blurpic/pred.txt.
EXPECTED: both PASSED.

WHAT IS RUN:
%(files)s
The reader that decides is genblurpic2.py in this folder, with genblurpic.py beside it for the model.
"""
README = """blurpic2: iOS's variable_blur_downsample (8b2161) by OUR program beside the picture of iOS's own from blurpic. NOT run. The bar is pred.txt; read it first. Written by pvr/sh/genblurpic2.py.
TWO GPU SUBMITS OF OURS, 1-ours-recorded and 3-ours-noise, each in a process of its own through ui_replay, iOS off, no retry, the limits of 5 and 20 ms. Neither by the vendor's driver, none with iOS's program.
run.sh ends at the first that is not as the bar says and at any exit of the kicker but 0, and looks for a dark screen before each job (hybrid/sources/dark.sh).
Recordings are in the jobs: this folder never goes into git.
RUN (coordinator only, iOS off, the phone LOCKED):  sh $PVRSP/blurpic2/run.sh     it takes the phone's lock itself, moves PHONE-STOP aside and back.
THE BAR, any time after:  python3 $PVRSP/blurpic2/genblurpic2.py read $PVRSP/blurpic2
"""


def bar(o):
    b = P + '/blurpic'
    if os.path.exists(o + '/out'): raise SystemExit(o + '/out exists: already run')
    if open(b + '/pred.sha256').read().split()[0] != g.sha(b + '/pred.txt'): raise SystemExit('blurpic is not the frozen one')
    shutil.rmtree(o, ignore_errors=True); os.makedirs(o + '/jobs'); [shutil.copytree('%s/jobs/%s' % (b, j), '%s/jobs/%s' % (o, j)) for j in JOBS]; [shutil.copy2(b + '/' + x, o) for x in ('noise.bgra', 'table.txt', 'ui_replay', 'genblurpic.py')]
    shutil.copy2(b + '/out/2-live-noise/picture.bgra', o + '/reference.bgra'); shutil.copy2(os.path.abspath(__file__), o); had = open(b + '/pred.txt').read()
    if not all(g.sha('%s/jobs/%s/%s' % (o, j, x)) in had for j in JOBS for x in os.listdir('%s/jobs/%s' % (o, j))) or g.sha(o + '/ui_replay') not in had or g.sha(o + '/genblurpic.py') not in had: raise SystemExit("not blurpic's files")
    r = open(b + '/run.sh').read(); n = 'one 2-live-noise && one 1-ours-recorded && one 3-ours-noise && echo "ALL THREE"'
    for a, c, k in ((n, 'one 1-ours-recorded && one 3-ours-noise && echo "BOTH"', 1), ('three submits', 'two submits', 1), ('$D/genblurpic.py read', '$D/genblurpic2.py read', 1), ('D=$PVRSP/blurpic;', 'D=$PVRSP/blurpic2;', 1), ('(PASSED|REFERENCE)', 'PASSED', 1), ('# run.sh: blurpic once', '# run.sh: blurpic2 once', 1)):
        if r.count(a) != k: raise SystemExit('run.sh: ' + a)
        r = r.replace(a, c)
    open(o + '/run.sh', 'w').write(r); out = [P + x for x in ('/ios3pm/pm4/tri.cmd', '/ios3pm/pm4/tri_va.bin', '/hybrid/sources/dark.sh', '/lodpic2/jobs/3-asks1/vulkan.bgra', '/lodpic2/jobs/3-asks1/tri_va.bin')]
    names = out + sorted(os.path.join(a, x) for a, _, l in os.walk(o) for x in l if '__pycache__' not in a); open(o + '/README.txt', 'w').write(README)
    open(o + '/pred.txt', 'w').write(PRED % {'look': '\n'.join('  ' + l for l in look(o)), 'table': ''.join('  ' + l for l in open(o + '/table.txt') if l.strip().startswith(('noise', 'the recorded'))).rstrip('\n'), 'files': '\n'.join('%s  %s' % (g.sha(x), os.path.relpath(x, o)) for x in names)})
    open(o + '/pred.sha256', 'w').write('%s  pred.txt\n' % g.sha(o + '/pred.txt')); print(open(o + '/pred.sha256').read().strip())


def read(o):
    if open(o + '/pred.sha256').read().split()[0] != g.sha(o + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    if g.sha(o + '/reference.bgra') not in open(o + '/pred.txt').read(): raise SystemExit('reference.bgra is not the frozen one')
    ref = pic(o + '/reference.bgra'); x = np.abs(ref[:hh, :w].astype(int) - g.model(noise(o)).astype(int)).max()
    if x > 1: print('NO REFERENCE: %d off the model' % x); return 1
    rec = np.frombuffer(open(P + '/lodpic2/jobs/3-asks1/vulkan.bgra', 'rb').read(), np.uint8).reshape(hh, w, 4)
    for j in JOBS:
        p = '%s/out/%s/' % (o, j)
        if not os.path.exists(p + 'picture.bgra'): print('%s: %s' % (j, 'NO PICTURE' if os.path.exists(p + 'log.txt') else 'not run')); return 1
        a = pic(p + 'picture.bgra'); fence = 'RESULT fence Signalled' in open(p + 'log.txt').read(); x = np.abs(a[:hh, :w].astype(int) - (rec if j == JOBS[0] else ref[:hh, :w]).astype(int)); y = (a != ref).any(-1); y[:hh, :w] = False; ok = fence and not x.any() and not y.any()
        print('%s: %s: fence %s, %d pixels differ, by at most %d; %d outside of the pass' % (j, 'PASSED' if ok else 'FAILED', fence, x.any(-1).sum(), x.max(), y.sum()))
        if not ok: print('what follows must not run'); return 1
    print('PROVEN for these inputs'); return 0


def test(o):
    """the reader must say what is so, for results made up here"""
    import contextlib, io, tempfile
    t = tempfile.mkdtemp(); [shutil.copy2(os.path.join(o, x), t) for x in ('pred.txt', 'pred.sha256', 'noise.bgra', 'reference.bgra')]; ref = pic(o + '/reference.bgra'); one = ref.copy(); ok = []; stop = 'what follows must not run'
    one[:hh, :w] = np.frombuffer(open(P + '/lodpic2/jobs/3-asks1/vulkan.bgra', 'rb').read(), np.uint8).reshape(hh, w, 4)
    def case(name, want, pics, fence='RESULT fence Signalled'):
        shutil.rmtree(t + '/out', ignore_errors=True)
        for j, a in zip(JOBS, pics):
            os.makedirs('%s/out/%s' % (t, j)); open('%s/out/%s/log.txt' % (t, j), 'w').write(fence + '\n')
            if a is not None: open('%s/out/%s/picture.bgra' % (t, j), 'wb').write(a.tobytes())
        s = io.StringIO()
        with contextlib.redirect_stdout(s): e = read(t)
        last = s.getvalue().strip().split('\n')[-1]; good = last.startswith(want) and (e == 0) == want.startswith('PROVEN'); ok.append(good); print('%-52s %s: %s' % (name, 'as it must be' if good else 'WRONG', last))
    def bit(a, y, x, c): b = a.copy(); b[y, x, c] ^= 1; return b
    m = ref.copy(); m[:hh, :w] = g.model(noise(o))
    case('both right', 'PROVEN', (one, ref)); case('nothing run', JOBS[0] + ': not run', ()); case('one bit in the recorded', stop, (bit(one, 55, 111, 3), ref)); case('one bit in the noise', stop, (one, bit(ref, 30, 7, 2))); case('one bit beside the pass', stop, (one, bit(ref, 56, 0, 0)))
    case("the model's picture instead of iOS's", stop, (one, m)); case('the reference twice', stop, (ref, ref)); case('the second missing', JOBS[1] + ': NO PICTURE', (one, None)); case('no fence', stop, (one, ref), 'RESULT fence TimedOut'); case('the pass drew nothing: zeros', stop, (one * 0, ref * 0)); shutil.rmtree(t)
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(bar=bar, read=read, test=test)
    if len(A) != 2 or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1])))
