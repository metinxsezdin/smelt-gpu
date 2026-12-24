#!/usr/bin/env python3
"""matpic2: iOS's colour matrix as a picture, second package; the first (genmatpic.py) stopped at its first picture on 2026-12-24. The inputs are the first one's. What was learned from it: its mask
was sampled with a linear filter, which mixed neighbours at the cells' edges; and the numbers of this Mac's model were wrong in 282 of 37,700 cases. So the vendor's own picture is the reference now.
usage: genmatpic2.py PKG FIRST OWN       writes PKG (the vendor's part) and PKG-own (our jobs, from OWN, the first package's)
       genmatpic2.py read PKG            after part (a): judges it, says how the model did, and puts the pictures beside our jobs; after part (b): judges that
"""
import glob, hashlib, inspect, multiprocessing, os, shutil, struct, subprocess, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import genmatpic as one, matrun as m
from fractions import Fraction as F
W, H, C, COLS, ROWS, N = one.W, one.H, one.C, one.COLS, one.ROWS, one.N
MASK = {'plain': lambda t: m.r32(F(t, 255)), 'twelve': lambda t: m.r32(F(t << 4 | t >> 4, 4095))}
JOBS = [('near0', 0, ''), ('near1', 1, ''), ('near2', 2, ''), ('lin1', 1, ' linear=1'), ('lin2', 2, ' linear=1')]
MIDDLE = [((6 * r + 3) * W + 6 * c + 3) * 4 for r in range(ROWS) for c in range(COLS)]
h = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()
get = lambda p: open(p, 'rb').read() if os.path.exists(p) else None


def start(): one.start(); m.BY_F32 = True


def case(a):
    """what the model says for one cell, in each way and with both readings of the mask"""
    b, g, r, al, s = a; d = [m.r32(F(x, 255)) for x in (r, g, b, al)]; out = []
    for k in ('plain', 'twelve'):
        for _, v in one.PATHS:
            o = one.live(one.PROG, d, MASK[k](s), v, False, 'exact'); out.append(bytes(int(min(max(o[i], 0.), 1.) * 255 + .5) for i in (2, 1, 0, 3)))
    return out


PRED = """Frozen before the run. A new package, not a second try: matpic (9590cfc8..) stopped at its first picture, as its bar says. What is asked is the same: does OUR program of iOS's colour matrix
(compiler/src/matrixfrag.rs) draw what the vendor's driver draws with the captured form, on each of its three ways to limit colours?
That the captured form, and our program, compute what iOS's own program computes is not asked here. It is shown by  python3 pvr/sh/symmatrix.py $PVRSP/matpic2-own/jobs/path0/tri_va.bin : 71
calculations of each against 75 of the live program 89802d, the same expressions with every rounding on all three ways, 31 places (loads, colours, constants) and none of them wrong; and the live
program's words, run on numbers with these places, give matpic's picture in 37,700 of 37,700 cells. Its own test, `symmatrix.py changes`: of 1,481 programs with one bit changed that still are
programs 1,471 are told apart; the other 10 compute the same (an absolute value of what cannot be negative; a half written twice, once in vain). Cut off, and so not shown by it: how the mask is sampled.

THE INPUT is matpic's, byte for byte: one earlier picture, one mask, 37,700 cases of 6 x 6 pixels, a matrix of its own for each way. NEW: the mask is sampled with nearest, as our jobs do.
THE REFERENCE is the vendor's picture, near0 to near2. No number computed on the Mac takes part in passing.

(a) THE VENDOR'S DRIVER, five submits. A picture near0, near1, near2 is a REFERENCE only if all of this holds; if it fails for one, nothing of (b) is run:
    1. the fence came in time and every cell of 6 x 6 pixels is of one colour (RESULT PASS);
    2. the program that was compiled, in the dump taken before the submit, is capmat's `all`, all %(words)d words of it;
    3. it is the picture of its own way: at least 99 %% of the cells are as the model has them for this way, and less than 60 %% as it has them for either of the others.
    lin1 and lin2 are INFORMATION: they decide nothing, come last, and stop nothing by what they show. A late or bad fence in them ends the run all the same.
(b) OUR JOBS, our program, our own submits, three, one for each way, in the order 0, 1, 2. PASSED for a way: ui_replay says EQUAL against the reference, and on the Mac picture.bgra is the reference,
    byte for byte, 1,357,200 pixels, all four channels. DROPPED, "says nothing", a refusal, no picture and any exit but 0 count as FAILED, not as "no result".
THE FIRST FAILURE ENDS THE RUN: a late or bad fence, a hang, a reboot, a lost phone, a picture that is not as the bar says. Nothing is run a second time.

WHAT THREE TIMES PASSED SHOWS: our program computes what the vendor's compiler makes of the captured form, on all three ways, for these matrices and inputs. The compiler's switch for it may then
name all three ways for shadow runs; whether a limit other than 0 is taken there on the strength of this run is the coordinator's to say.
WHAT IT DOES NOT SHOW: other draws in the same pass; a texture with several levels or a linear filter; colours above 1 in the earlier picture, for it is BGRA8; and the %(left)s cases matpic's table left out.

THE MODEL'S BLIND TRY, information only. Its three changes were fitted on matpic's path 0, which had a linear filter, and made that picture right in 37,700 of 37,700 cells (before: 37,418):
    1. the linear filter makes of a mask byte t the number (t << 4 | t >> 4) / 4095;   2. a half is rounded to f32 first, then to half;   3. a pair of halves and a third are summed with one rounding.
    PREDICTED, each cell looked at in its middle (in matpic 3 cells were not of one colour even inside), none of these pictures ever seen:
      lin1   37,700 of 37,700 cells right with model `twelve` (all three changes)
      lin2   37,700 of 37,700 cells right with model `twelve`
      near0, near1, near2   37,700 of 37,700 each with ONE of two models, the same one for all three: `plain` (changes 2 and 3, the mask as t / 255) or `twelve`. For nearest nothing was measured,
             so which one is left open. The two models differ in %(differ)s cells of the three pictures together, so the pictures decide it.
    Fewer right: the rules are wrong or not whole, and that is reported with the number. Nothing is fitted again on these pictures without saying so.
EXPECTED: (a) three references; (b) passed three times.
"""
README = """matpic2 and matpic2-own: iOS's colour matrix (89802d, 9.1 %% of the fragment binds) drawn as a picture on each of its three ways to limit colours, NOT run.
Written by pvr/sh/genmatpic2.py. The bar is pred.txt; read it first. This is NOT a package that only compiles: it submits.

EIGHT GPU SUBMITS, each in a process of its own, no retry:
  (a) five by the vendor's driver, plain Vulkan (pvr/matpic.c, as push/captri): near0, near1, near2, then lin1, lin2. Each writes the driver's small buffers to a dump, uploads the earlier picture and
      the mask, draws one triangle over 780x1740 and copies the picture back, in one submit. The fence has 2 s. A hang or a failed submit exits with 124, and runcap.py stops by itself; so it does at a
      picture whose cells are not of one colour (--stop-on-fail). push/vadump_gfx.so is pvr/tools/learn/vastop.c here: it watches the driver's calls and reads the buffers they map.
  (b) three of OUR OWN submits through ui_replay --compare (sha256 %(replay)s..): matpic2-own/jobs/path0, path1, path2, the same jobs as matpic-own's. One draw of six indices over 780x1740, the
      vertex program is the vendor's, the fragment program is OURS. The pictures they are compared with come from (a) and are put there by `read`.
Needs in (a): dynamicRenderingLocalRead, dynamicRendering, shaderFloat16, uniform 16-bit storage, independentBlend (path 0 of matpic had them).

RUN (coordinator only: iOS off; PHONE-STOP moved aside and put back as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/matpic2 && shasum -a 256 -c pred.sha256) && (cd $PVRSP && grep -E '^[0-9a-f]{64}  ' matpic2/pred.txt | shasum -a 256 -c | grep -v ': OK')    # the second must print nothing
  # (a), with the phone lock taken:
  python3 pvr/sh/runcap.py $PVRSP/matpic2 --phone /data/local/tmp/smeltmatpic2 --stop-on-fail
  python3 pvr/sh/genmatpic2.py read $PVRSP/matpic2       # must say REFERENCE for 0, 1 and 2, and then puts them beside our jobs; else stop here
  # (b), with the lock RELEASED: run_replay.sh takes it itself, and stops with 4 at a hang, a reboot or a lost phone. After any exit but 0 nothing more is run.
  export UI_REPLAY=$PVRSP/matpic2-own/ui_replay
  for n in 0 1 2; do pvr/sh/run_replay.sh $PVRSP/matpic2-own/out/path$n $PVRSP/matpic2-own/jobs/path$n --compare || break; done
  python3 pvr/sh/genmatpic2.py read $PVRSP/matpic2       # the bar, for both parts
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/matpic2 --list
"""


def tools(): return glob.glob(os.path.expanduser('~/Android/sdk/ndk/29.0.14206865') + '/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android33-clang')[0]


def program():
    """capmat's `all`, the words the vendor compiled: only this Mac has them"""
    import learn
    return b''.join(struct.pack('<I', w) for g in learn.program(os.path.join(os.environ['PVRSP'], 'capmat/out/all.va.ta3d')) for w in g)


def main(d, first, own):
    d, first, own = map(os.path.abspath, (d, first, own)); mine = d + '-own'; root = os.path.dirname(d)
    for x in (d, mine):
        if os.path.isdir(x + '/out') and os.listdir(x + '/out'): raise SystemExit(x + '/out exists: already run')
        shutil.rmtree(x, ignore_errors=True)
    t = d + '/push/table'; os.makedirs(t); src = first + '/push/table/'
    for n in ['before.bgra', 'mask.a8', 'tri.vert.spv', 'tri.frag.spv', 'table.txt'] + ['path%d.%s' % (p, e) for p in range(3) for e in ('b1', 'words')]: shutil.copy2(src + n, t)
    B, M_ = get(t + '/before.bgra'), get(t + '/mask.a8'); X = [tuple(B[i:i + 4]) + (M_[i // 4],) for i in MIDDLE]
    with multiprocessing.get_context('fork').Pool(6, start) as p: R = p.map(case, X, 200)
    for i, n in enumerate('%s%d' % (k, p) for k in ('plain', 'twelve') for p in range(3)): open('%s/%s.cells' % (d, n), 'wb').write(b''.join(r[i] for r in R))
    differ = sum(r[p] != r[p + 3] for r in R for p in range(3))
    for p in range(3): open('%s/path%d.bgra' % (t, p), 'wb').write(b'\0' * (W * H * 4))             # matpic.c asks for it; with check=0 nothing looks at it
    CC = tools(); W_ = ['-Wall', '-Wextra', '-Werror', '-Wno-missing-field-initializers', '-Wno-unused-parameter']
    subprocess.run([CC, '-O1', *W_, '-o', d + '/push/captri', HERE + '/../matpic.c', '-lvulkan'], check=True); subprocess.run([CC, '-O2', '-s', *W_, '-o', d + '/push/vadump_gfx.so', HERE + '/../tools/learn/vastop.c', '-shared', '-fPIC'], check=True)
    shutil.copy2(first + '/push/fulllog_gfx.so', d + '/push/')
    open(d + '/jobs.txt', 'w').write('# matpic2, part (a): five submits by the vendor\'s driver, see README.txt\n' + ''.join('%s va dir=table path=%d check=0%s out=o/%s.bgra\n' % (n, p, x, n) for n, p, x in JOBS))
    for p in range(3):
        j = '%s/jobs/path%d' % (mine, p); os.makedirs(j)
        for n in ('tri.cmd', 'tri_va.bin', 'before.bgra'): shutil.copy2('%s/jobs/path%d/%s' % (own, p, n), j)
        if h(j + '/before.bgra') != h(t + '/before.bgra'): raise SystemExit('path %d: the job has another earlier picture' % p)
    for n in ('ui_replay', 'COMMIT'): shutil.copy2(own + '/' + n, mine)
    names = [d + '/jobs.txt', root + '/ios3pm/pm4/tri.cmd', root + '/ios3pm/pm4/tri_va.bin'] + sorted(os.path.join(a, f) for x in (d + '/push', mine) for a, _, l in os.walk(x) for f in l) + sorted(d + '/' + f for f in os.listdir(d) if f.endswith('.cells'))
    left = open(t + '/table.txt').read().split('\n')[0].split(', ')[1].split(' ')[0]
    text = PRED % dict(words=len(program()) // 4, left=left, differ=differ) + '\nWHAT IS RUN, AND WHAT THE MODEL SAYS (.cells, one pixel a cell):\n' + ''.join('%s  %s\n' % (h(a), os.path.relpath(a, root)) for a in names) + '\nTHE INPUT, as matpic counted it (its own model, only to show what is in it):\n' + open(t + '/table.txt').read()
    open(d + '/pred.txt', 'w').write(text); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % h(d + '/pred.txt')); open(d + '/README.txt', 'w').write(README % dict(replay=h(mine + '/ui_replay')[:16]))
    print(open(d + '/pred.sha256').read().strip()); print('the two readings of the mask differ in', differ, 'cells')


def read(d):
    d = os.path.abspath(d); mine = d + '-own'
    if open(d + '/pred.sha256').read().split()[0] != h(d + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    model = {k + str(p): get('%s/%s%d.cells' % (d, k, p)) for k in ('plain', 'twelve') for p in range(3)}; prog = program(); fine = []; bad = 0
    right = lambda x, y: sum(x[4 * i:4 * i + 4] == y[4 * i:4 * i + 4] for i in range(N)); cells = lambda g: b''.join(g[i:i + 4] for i in MIDDLE)
    for n, p, x in JOBS:
        g, log, dump = get('%s/out/%s.bgra' % (d, n)), (get('%s/out/%s.out' % (d, n)) or b'').decode('utf-8', 'replace'), get('%s/out/%s.va.ta3d' % (d, n))
        if not g: print('(a) %s: not run' % n); bad += not x; continue
        c = cells(g); w = {k: right(c, model[k + str(p)]) for k in ('plain', 'twelve')}; about = 'model right in: plain %d, twelve %d of %d cells' % (w['plain'], w['twelve'], N)
        whole = 'RESULT PASS' in log; same = bool(dump) and prog in dump; own = max(w.values()); others = [max(right(c, model[k + str(q)]) for k in ('plain', 'twelve')) for q in range(3) if q != p]
        if x: print('(a) %s: information: %s; the program is capmat\'s %s; %s' % (n, next((l.split(': ', 1)[1] for l in log.split('\n') if 'for information' in l), 'no line'), same, about)); continue
        ok = len(g) == W * H * 4 and whole and same and own >= .99 * N and max(others) < .6 * N; bad += not ok; fine.append(ok)
        print('(a) %s: %s: cells of one colour %s, program is capmat\'s %s, cells as this way has them %d, as the others %s; %s' % (n, 'REFERENCE' if ok else 'NO REFERENCE', whole, same, own, others, about))
        if ok:
            v = '%s/jobs/path%d/vulkan.bgra' % (mine, p)
            if get(v) != g: open(v, 'wb').write(g)
    if len(fine) < 3 or not all(fine): print('(b) must not run'); return 1
    for p in range(3):
        g, o = get('%s/out/near%d.bgra' % (d, p)), '%s/out/path%d' % (mine, p); b = get(o + '/picture.bgra'); log = (get(o + '/log.txt') or b'').decode('utf-8', 'replace')
        if b is None and not log: print('(b) path %d: not run' % p); bad += 1; continue
        ok = b == g and 'EQUAL' in log and 'DROPPED' not in log and 'SAYS NOTHING' not in log.upper(); bad += not ok
        print('(b) path %d: %s' % (p, 'PASSED' if ok else 'FAILED: ' + ('no picture' if b is None else '%d pixels differ' % sum(b[i:i + 4] != g[i:i + 4] for i in range(0, len(g), 4)))))
    return bad > 0


if __name__ == '__main__':
    if len(sys.argv) == 3 and sys.argv[1] == 'read': sys.exit(read(sys.argv[2]))
    if len(sys.argv) != 4: raise SystemExit(__doc__)
    main(*sys.argv[1:])
