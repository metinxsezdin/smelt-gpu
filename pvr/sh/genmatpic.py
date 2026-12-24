#!/usr/bin/env python3
"""The input table of matpic: iOS's colour matrix (89802d) on one picture and one mask, once for each of its three ways to limit colours. Everything in it is ours but for the live
program's words, which only this Mac has (hybrid/vert/livefrag/matrix.tsv, never git); they make the expected pictures.
usage: genmatpic.py OUTDIR              the table
       genmatpic.py bar PKG OWN         writes PKG/pred.txt, pred.sha256 and README.txt for both parts: PKG the vendor's (with push/table), OWN our three jobs (uiown's maker)
       genmatpic.py read PKG OWNOUT     after the run: PKG/out/pathN.bgra and OWNOUT/pathN/picture.bgra with each other and with the table, by the bar
  before.bgra   the earlier picture, 780x1740 BGRA8: what the program reads in place      mask.a8   the texture, of which it reads alpha alone, a texel for each pixel
  pathN.b1      bytes 96 to 151 of buffer 1 as iOS lays them out                          pathN.words   the 25 words of our block that belong to them (registers 2 to 26)
  pathN.bgra    the picture expected of it                                                table.txt     what is in it, counted
The picture is 130 x 290 cells of 6 x 6 pixels, each cell one case. A case whose pixel depends on what this Mac cannot know (whether a fused operation rounds once or twice, a reciprocal's
last bit, a tie at the end) is left out: the expected picture is one, not several."""
import hashlib, inspect, multiprocessing, os, random, struct, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import matrun as m
W, H, C = 780, 1740, 6; COLS, ROWS = W // C, H // C; N = COLS * ROWS
h = m.h16; LIM = h(128 / 255)
# columns are r g b a of the result; none is symmetric, and none is another's transpose
PATHS = [
    ('no limit', dict(M=[[.62, -.18, .3, .05], [.21, 1.1, -.4, 0.], [-.35, .27, .9, -.1], [.08, -.05, .02, .93], [.04, .11, -.07, .02]], lim=0., mode=1., qr=1., qw=1.)),
    ('scaled', dict(M=[[.1, 1., -.45, 0.], [-.3, 0., .75, .2], [1.2, 0., .15, -.25], [0., 0., .1, 1.], [-.12, 0., .06, 0.]], lim=LIM, mode=1., qr=1., qw=1.)),
    ('cut', dict(M=[[-1.4, 1., .35, 0.], [.5, 0., -1.1, 0.], [.9, 0., .8, .3], [-.2, 0., 0., 1.], [0., 0., -.1, 0.]], lim=LIM, mode=0., qr=.9, qw=1.05)),
]
for _, v in PATHS: v['M'] = [[h(x) for x in r] for r in v['M']]; v['qr'], v['qw'] = h(v['qr']), h(v['qw'])


def program():
    p = os.path.join(os.environ['PVRSP'], 'hybrid/vert/livefrag/matrix.tsv')
    l = next(l for l in open(p) if l.startswith('89802d\t')); return m.parse([int(x, 16) for x in l.rstrip('\n').split('\t')[3].split()])


def pack(a, b): return m.hb(a) | m.hb(b) << 16


def live(P, d, s, v, twice, rcp):
    """iOS's program on one pixel, as its per-draw program and its loads give it the constants"""
    M = v['M']; R = {i: m.fb(d[i]) for i in range(4)}
    for r, k in ((12, 0), (4, 1), (6, 2), (8, 3), (10, 4)): R[r] = pack(M[k][0], M[k][1]); R[r + 1] = pack(M[k][2], M[k][3])
    b = next(i for k, _, i in P if k == 'tile'); cut = next(i for k, x, i in P if k == 'other' and i > b and x.startswith('0005014e'))
    lo = any(x == (17, 'lo') for x in m.unwritten(P, b))
    R[17] = pack(s, 0) if lo else m.fb(s); R[19] = pack(v['qr'], 0); R[21] = pack(v['lim'], v['mode'])
    S = {72: m.fb(m.K38), 73: m.fb(-.75)}
    R = m.run([x for x in P if x[2] < cut], R, S, b, twice, rcp); R[2] = pack(v['qw'], 0)
    R = m.run([x for x in P if x[2] > cut], R, S, b, twice, rcp)
    return [m.bh(R[0]), m.bh(R[0] >> 16), m.bh(R[1]), m.bh(R[1] >> 16)]


def pixel(o):
    """BGRA8 of four halves; None: too near a tie"""
    r = []
    for x in (o[2], o[1], o[0], o[3]):
        x = min(max(x, 0.), 1.) * 255
        if abs(x % 1 - .5) < .004: return None
        r.append(int(x + .5))
    return bytes(r)


def limits(d, s, v):
    """where the largest colour before the limit lies: its distance to the limit in steps of a half there; for the tally alone"""
    M = v['M']; e = [h(v['qr'] * x) for x in d[:3]]; n = [h(x / max(d[3], m.K38)) for x in e]
    c = [h(h(h(h(h(n[0] * M[0][k]) + h(n[1] * M[1][k])) + h(n[2] * M[2][k])) + h(M[3][k] * d[3])) + M[4][k]) for k in range(4)]
    al = min(max(c[3], 0.), 1.); pa = h(al * s); y = [h(h(h(x * al) * s) / max(pa, m.K38)) for x in c[:3]]; return y, pa


def case(c):
    P, (b, g, r, a, s) = PROG, c; d = [m.r32(x / 255) for x in (r, g, b, a)]; s = h(s / 255); out = []
    for _, v in PATHS:
        q = {pixel(live(P, d, s, v, t, k)) for t in (True, False) for k in m.RCP}
        if len(q) != 1 or None in q: return None
        others = [pixel(live(P, d, s, dict(v, lim=l, mode=w), True, 'exact')) for l, w in ((0., 1.), (v['lim'] or LIM, 1.), (v['lim'] or LIM, 0.))]
        y, pa = limits(d, s, v); out.append((q.pop(), others, max(y), min(y), pa))
    return out


def cases():
    """first the edges, then values about the limit, then many: (b, g, r, a, mask)"""
    rnd = random.Random(20261224); L = []
    for s in (0, 1, 2, 127, 128, 254, 255):
        for a in (0, 1, 2, 64, 127, 128, 254, 255):
            for r in (0, a // 2, a):
                for g in (0, a // 2, a):
                    for b in (0, a): L.append((b, g, r, a, s))
    for a in (255, 254, 128, 51):
        for s in (255, 200, 128, 60):
            for dr in range(-3, 4):
                for g in (0, a // 5): 
                    for b in (0, a // 6): L.append((b, g, min(max(round(a * 128 / 255) + dr, 0), 255), a, s))
    L = list(dict.fromkeys(L)); seen = set(L)
    while len(L) < 2 * N:
        a = 255 if rnd.random() < .25 else rnd.randrange(256); top = a if rnd.random() < .75 else 255     # a quarter with colours above their alpha, as no premultiplied picture has them
        c = tuple(rnd.randrange(top + 1) for _ in range(3)) + (a, 255 if rnd.random() < .2 else rnd.randrange(256))
        if c not in seen: seen.add(c); L.append(c)
    return L


def start(): global PROG; PROG = program()


def main(d):
    os.makedirs(d, exist_ok=True); L = cases(); K = []; left = 0
    with multiprocessing.get_context('fork').Pool(4, start) as pool:
        for c, r in zip(L, pool.imap(case, L, 200)):
            if r is None: left += 1; continue
            K.append((c, r))
            if len(K) == N: pool.terminate(); break
    assert len(K) == N, len(K)
    random.Random(1).shuffle(K); wide = lambda px: b''.join(b''.join(px[i * COLS + j] * C for j in range(COLS)) * C for i in range(ROWS))
    files = {'before.bgra': wide([bytes(c[:4]) for c, _ in K]), 'mask.a8': wide([bytes(c[4:]) for c, _ in K])}; say = []
    say.append('%d cases, %d left out for what this Mac cannot know' % (N, left))
    for p, (name, v) in enumerate(PATHS):
        half = [x for r in v['M'] for x in r] + [v['lim'], v['mode'], 0., 0., 0., 0., v['qw'], v['qr']]
        b1 = b''.join(struct.pack('<e', x) for x in half); assert len(b1) == 56
        at = lambda byte: struct.unpack_from('<e', b1, byte - 96)[0]; raw = lambda byte: struct.unpack_from('<I', b1, byte - 96)[0]
        words = [m.fb(at(150))] + [m.fb(at(x)) for x in range(96, 128, 2)] + [m.fb(at(136)), m.fb(at(148)), raw(128), raw(132), raw(136), 0x38d1c000, m.fb(-.75), 0]
        files['path%d.b1' % p] = b1; files['path%d.words' % p] = (' '.join('%08x' % w for w in words) + '\n').encode(); files['path%d.bgra' % p] = wide([r[p][0] for _, r in K])
        dif = [sum(r[p][0] != r[p][1][q] for _, r in K) for q in range(3)]; step = lambda x: round((x - LIM) / 2 ** -11)
        near = {n: sum(step(r[p][2]) == n and r[p][4] > 0 for _, r in K) for n in (-1, 0, 1)}
        say.append('path %d (%s): cases whose pixel would be another if path 0, 1, 2 had run: %s; %d different pixels; largest colour above the limit %d, a step below, at, a step above it: %d, %d, %d; a colour under -0.75: %d, under 0: %d; '
                   'alpha 0: %d, alpha 1: %d; unchanged from before: %d' % (p, name, dif, len({r[p][0] for _, r in K}), sum(r[p][2] > LIM for _, r in K), near[-1], near[0], near[1], sum(r[p][3] < -.75 for _, r in K), sum(r[p][3] < 0 for _, r in K),
                   sum(r[p][4] == 0 for _, r in K), sum(r[p][4] == 1 for _, r in K), sum(r[p][0] == bytes(c[:4]) for c, r in K)))
        assert dif[p] == 0 and all(x >= 100 for q, x in enumerate(dif) if q != p), dif
    say.append('mask 0: %d, 255: %d; colours in the earlier picture: %d' % (sum(c[4] == 0 for c, _ in K), sum(c[4] == 255 for c, _ in K), len({c[:4] for c, _ in K})))
    files['table.txt'] = ('\n'.join(say) + '\n').encode()
    for n, b in files.items(): open(os.path.join(d, n), 'wb').write(b)
    open(os.path.join(d, 'SHA256SUMS'), 'w').write(''.join('%s  %s\n' % (hashlib.sha256(b).hexdigest(), n) for n, b in sorted(files.items())))
    print('\n'.join(say))


PRED = """Frozen before the run. What is asked: does OUR program of iOS's colour matrix (compiler/src/matrixfrag.rs) draw what iOS's own program draws, on each of its three ways to limit colours?
In iOS's recorded passes only the first way was ever taken.

THE INPUT is the same in both parts: one earlier picture and one mask (37,700 cases of 6 x 6 pixels), and for each way a matrix, a limit and factors of its own. table.txt counts what is in it.
THE EXPECTED PICTURES were computed on the Mac from iOS's own program, word by word, before anything was drawn. If another way had run, at least 18,839 of the 37,700 cases would look different.

(a) THE VENDOR'S DRIVER, our shader's captured form, three submits. PASSED for a way: the picture is the expected one in every one of 1,357,200 pixels, all four channels (RESULT PASS).
    Any difference: FAILED; then (b) is not run at all, for then either the expectation or the captured form is wrong, and that must be explained first.
(b) OUR JOBS, our program, our own submits, three, one for each way, in the order 0, 1, 2. PASSED for a way: ui_replay says EQUAL, and on the Mac picture.bgra is, byte for byte, both the expected
    picture and the picture of (a). Not "off by one", not "nearly all pixels".
    DROPPED, "says nothing", a refusal, no picture and any exit but 0 count as FAILED, not as "no result".
THE FIRST FAILURE ENDS THE RUN, in (a) as in (b): a late or bad fence, a hang, a reboot, a lost phone, or a wrong picture. Nothing is run a second time; the ways behind it stay open.

WHAT THREE TIMES PASSED SHOWS: our program computes what iOS's does, on all three ways, for these matrices and inputs. The compiler's switch for it may then name all three ways
for shadow runs; whether a limit other than 0 is taken there on the strength of this run is the coordinator's to say.
WHAT IT DOES NOT SHOW: other draws in the same pass; a texture with several levels; colours above 1 in the earlier picture, for it is BGRA8 and cannot hold them: values above 1 and below 0 come from the
matrix alone; and %(left)s, which were left out of the table.
EXPECTED: (a) passed three times, (b) passed three times.
"""
README = """matpic and matpic-own: iOS's colour matrix (89802d, 9.1 %% of the fragment binds) drawn as a picture on each of its three ways to limit colours, NOT run.
Written by pvr/sh/genmatpic.py; the jobs of part (b) by the maker in platform/src/uiown.rs (own-gpu3 %(commit)s). The bar is pred.txt; read it first.

SIX GPU SUBMITS, each in a process of its own, no retry:
  (a) three by the vendor's driver, plain Vulkan (pvr/matpic.c, as push/captri): path0, path1, path2. Each uploads the earlier picture and the mask, draws one triangle over 780x1740, copies the
      picture back. The fence has 2 s. A hang or a failed submit exits with 124, and runcap.py stops by itself; so it does at a wrong picture (--stop-on-fail).
  (b) three of OUR OWN submits through ui_replay --compare (sha256 %(replay)s..): jobs/path0, path1, path2. One draw of six indices over 780x1740, the vertex program is the vendor's, the
      fragment program is OURS. Limits: ui_replay's own fence limit, and 20 s for the process. The jobs lie in $PVRSP/matpic-own.
Needs in (a): dynamicRenderingLocalRead, dynamicRendering, shaderFloat16, uniform 16-bit storage, independentBlend (capmat had them). Without one it says FAIL features and sends nothing.
%(n)d MB go to the phone and about 32 MB come back.

RUN (coordinator only: iOS off; PHONE-STOP moved aside and put back as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/matpic && shasum -a 256 -c pred.sha256) && (cd $PVRSP && grep -E '^[0-9a-f]{64}  ' matpic/pred.txt | shasum -a 256 -c | grep -v ': OK')    # the second must print nothing
  # (a), with the phone lock taken:
  python3 pvr/sh/runcap.py $PVRSP/matpic --phone /data/local/tmp/smeltmatpic --stop-on-fail
  python3 pvr/sh/genmatpic.py read $PVRSP/matpic $PVRSP/matpic-own-out       # must say (a) PASSED for 0, 1 and 2; else stop here
  # (b), with the lock RELEASED: run_replay.sh takes it itself, and stops with 4 at a hang, a reboot or a lost phone. After any exit but 0 nothing more is run.
  export UI_REPLAY=$PVRSP/matpic-own/ui_replay
  for n in 0 1 2; do pvr/sh/run_replay.sh $PVRSP/matpic-own-out/path$n $PVRSP/matpic-own/jobs/path$n --compare || break; done
  python3 pvr/sh/genmatpic.py read $PVRSP/matpic $PVRSP/matpic-own-out       # the bar, for both parts
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/matpic --list   and   run_replay.sh .. --compare --dry
"""


def bar(d, own):
    h = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); t = open(d + '/push/table/table.txt').read(); left = t.split('\n')[0].split(', ')[1].split(' left')[0]
    for p in range(3):
        j = '%s/jobs/path%d/' % (own, p)
        if h(j + 'before.bgra') != h(d + '/push/table/before.bgra') or h(j + 'vulkan.bgra') != h(d + '/push/table/path%d.bgra' % p): raise SystemExit('path %d: the job is not of this table' % p)
    size = sum(os.path.getsize(os.path.join(a, f)) for x in (d + '/push', own) for a, _, l in os.walk(x) for f in l) // 1000000
    pm4 = os.path.join(os.path.dirname(os.path.abspath(d)), 'ios3pm/pm4')                   # what run_replay.sh sends along; ui_replay makes its base of it
    names = [(x, h(x)) for x in [d + '/jobs.txt', pm4 + '/tri.cmd', pm4 + '/tri_va.bin'] + sorted(os.path.join(a, f) for x in (d + '/push', own) for a, _, l in os.walk(x) for f in l)]
    text = PRED % dict(left=left + ' cases whose pixel depends on roundings this Mac cannot know') + '\nWHAT IS RUN:\n' + '\n'.join('%s  %s' % (b, os.path.relpath(a, os.path.dirname(os.path.abspath(d)))) for a, b in names) + '\n\nTHE TABLE:\n' + t
    open(d + '/pred.txt', 'w').write(text); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % h(d + '/pred.txt'))
    open(d + '/README.txt', 'w').write(README % dict(commit=open(own + '/COMMIT').read().strip(), replay=h(own + '/ui_replay')[:16], n=size)); print(open(d + '/pred.sha256').read().strip())


def read(d, out):
    if open(d + '/pred.sha256').read().split()[0] != hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest(): raise SystemExit('pred.txt is not the frozen one')
    get = lambda p: open(p, 'rb').read() if os.path.exists(p) else None; bad = 0
    for p in range(3):
        want, a, b = get(d + '/push/table/path%d.bgra' % p), get(d + '/out/path%d.bgra' % p), get('%s/path%d/picture.bgra' % (out, p)); log = (get('%s/path%d/log.txt' % (out, p)) or b'').decode('utf-8', 'replace')
        far = lambda x, y: 'no picture' if x is None else 'size %d' % len(x) if len(x) != len(y) else '%d pixels differ' % sum(x[i:i + 4] != y[i:i + 4] for i in range(0, len(y), 4))
        for part, x, ok in (('(a) the vendor', a, a == want), ('(b) ours', b, b == want and b == a and 'EQUAL' in log and 'DROPPED' not in log and 'SAYS NOTHING' not in log.upper())):
            print('path %d %-15s %s' % (p, part, 'PASSED' if ok else 'not run' if x is None and not (part[1] == 'b' and log) else 'FAILED: ' + far(x, want))); bad += not ok
    return bad > 0


if __name__ == '__main__':
    if len(sys.argv) == 4 and sys.argv[1] == 'bar': bar(*map(os.path.abspath, sys.argv[2:])); sys.exit(0)
    if len(sys.argv) == 4 and sys.argv[1] == 'read': sys.exit(read(*map(os.path.abspath, sys.argv[2:])))
    if len(sys.argv) != 2: raise SystemExit(__doc__)
    main(sys.argv[1])
