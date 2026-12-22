#!/usr/bin/env python3
"""Learn the USC encodings from the phone's vendor compiler in a loop (pvr/SOLVER-NOTES.md, "Learn loop").

  learn.py next [DIR]     write the next batch package from what the solver cannot decide yet (default $PVRSP/learnN)
  learn.py take DIR       read a finished batch (DIR/out): controls first, then the score of the predictions the model
                          froze in pred.txt before the run, then add it to the known captures
  learn.py report [-v]    per pool and field: decoded / partial / unknown, values, captures, contradictions, held-out scores
  learn.py selftest       normal form round trip on every labelled group; shuffled labels must decode nothing
  learn.py defaults       count groups that contradict the "trailing default word is dropped" rule in every dump on disk
State: $PVRSP/learn/state.json (list of batches; taken or not). No adb here; the package is run with pvr/sh/runcap.py.
The packages, dumps and pred.txt hold vendor-derived words: they stay in $PVRSP, never in git."""
import glob, hashlib, json, os, shutil, subprocess, sys
from collections import Counter, defaultdict
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import gen, fit, norm, records  # noqa: E402  (gen first: see its note on dis)
P = records.PVRSP
STATE = os.path.join(P, 'learn', 'state.json')
PER_JOB = {'c': 22, 'g': 10}


def state():
    return json.load(open(STATE)) if os.path.exists(STATE) else {'batches': []}


def save(s):
    os.makedirs(os.path.dirname(STATE), exist_ok=True); json.dump(s, open(STATE, 'w'), indent=1)


def known(extra=()):
    """-> {pool: records}, positional programs, {source: left-out Counter}"""
    R, pos, skip = [], [], {}
    for k in ('float', 'int'):
        r, s = records.compute(k); R += [x for x in r if (x['cls'] == 'int') == (k == 'int')]; skip['old compute, labels of the %s pool' % k] = s
    for b in state()['batches']:
        if b['taken']: r, p, s = records.learn(b['dir']); R += r; pos += p; skip[b['name']] = s
    v, s = records.vertex(); skip['vertex'] = s
    pools = {c: fit.dedupe([r for r in R if r['cls'] == c]) for c in ('float', 'int', 'cvt')}; pools['vertex float'] = fit.dedupe(v)
    return {k: x for k, x in pools.items() if x}, pos, skip


# ------------------------------------------------------------------ positional families
def positional(pos):
    """programs whose groups carry no slot labels: per family, the programs of its most common shape; every group position
    is solved against the shader's own variables (registers, lanes, immediates) by the same strict model"""
    F = defaultdict(list); out = {}
    for p in pos: F[p['fam']].append(p)
    for f, L in sorted(F.items()):
        shape = lambda p: tuple((norm.cls(g), len(g) if norm.cls(g) not in norm.KNOWN else 0) for g in p['groups'])
        c = Counter(shape(p) for p in L); s, n = c.most_common(1)[0]; M = []
        for i in range(len(s)):
            R = []
            for p in L:
                if shape(p) != s or p['held']: continue
                b = norm.norm(p['groups'][i])
                if b is None: b = sum((w & norm.W) << 32 * k for k, w in enumerate(p['groups'][i][:3]))
                R.append(dict(name=p['name'], words=p['groups'][i], bits=b, num=dict(p['vars']), src={k: 'R' for k in p['vars']}, cat=dict(p.get('attrs') or {}), ctx={}))
            M.append(fit.Model(R, floats=False) if R else None)
        out[f] = dict(programs=len(L), shape=len(s), same=n, shapes=len(c), models=M, held=[p for p in L if p['held'] and shape(p) == s])
    return out


def pos_score(fam):
    """whole held-out programs predicted group by group"""
    ok = bad = ref = 0
    for p in fam['held']:
        for g, M in zip(p['groups'], fam['models']):
            if M is None: continue
            r = dict(num=dict(p['vars']), src={k: 'R' for k in p['vars']}, cat=dict(p.get('attrs') or {}), ctx={})
            v, und, un = M.predict(r); b = norm.norm(g)
            if b is None: b = sum((w & norm.W) << 32 * k for k, w in enumerate(g[:3]))
            if und or un: ref += 1
            elif v == b: ok += 1
            else: bad += 1
    return ok, bad, ref


# ------------------------------------------------------------------ next
def seen_weights(M): return {x for x in M.sl}
def ctxbits(M): return {p for p in fit.BITS if M.rules[p] and all(u[0] == 'ctx' for u in M.rules[p])}


def next_(d=None):
    st = state()
    if st['batches'] and not st['batches'][-1]['taken'] and not glob.glob(st['batches'][-1]['dir'] + '/out/*'): st['batches'].pop()      # never run: write it again
    n = len(st['batches']) + 1; name = 'learn%d' % n; d = os.path.abspath(d or os.path.join(P, name))
    if st['batches'] and not st['batches'][-1]['taken']: raise SystemExit('batch %s is not taken yet: run it and `take` it first' % st['batches'][-1]['name'])
    if glob.glob(d + '/out/*'): raise SystemExit(d + '/out exists: batch already run')
    pools, pos, _ = known(); MM = {k: fit.Model(pools[k], floats=k == 'float') for k in ('float', 'cvt')}; M = MM['float']
    def undecided(s):
        o = []
        for r in records.hypo(s):
            m = MM[records.pool(r['cat']['op'])]; v, und, un = m.predict(r); o += un + ['u%d' % p for p in und if p not in ctxbits(m)]
        return sorted(set(o))
    solved = {f for f, x in positional(pos).items() if x['models'] and all(m and not m.table()['unknown'] and all(y['status'] == 'decoded' for y in m.table()['fields'] if y['field'][:3] == 'reg') for m in x['models'])}
    done = [x for b in st['batches'] for x in json.load(open(b['dir'] + '/spec.json')) if not x['name'].startswith('ctl_') and not x.get('old')]; had = {x['name'] for x in done}
    S, empty = gen.choose(undecided, solved, seen_weights(M), done, seed=6 + n); frag, vert = gen.fragments(); frag = [x for x in frag if x['fam'] not in solved]
    empty += sorted({x['fam'] for x in frag if x['name'] in had}); frag = [x for x in frag if x['name'] not in had]
    if empty: print('still open, but every shader of the template was captured; needs a new template in gen.py:', ', '.join(empty))
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/push/lists')
    bad = gen.compile_all(S + frag, d + '/push', vert)
    shutil.move(d + '/push/src', d + '/src')
    if bad: print('COMPILE FAILURES:', *bad[:10], sep='\n  '); return 1
    package(d, name, S, frag)
    predictions(d, S, MM)
    json.dump(S + frag, open(d + '/spec.json', 'w'), indent=0)
    st['batches'].append(dict(name=name, dir=d, taken=False, shaders=len(S) + len(frag))); save(st)
    why = Counter((s['why'].split(':')[0] if s['why'][:4] == 'open' else s['why'].split(' ')[0]) for s in S + frag)
    print('%s: %d compute shaders (compile only) + %d fragment draws, %d jobs' % (d, len(S), len(frag), len(open(d + '/jobs.txt').read().split('\nL')) - 1), dict(why))
    return 0


def package(d, name, S, frag):
    """runcap.py layout: push/captri = learncap.c, push/captri_gfx = the captri build of capintr3 with its two dump libraries"""
    ndk = os.path.expanduser(os.environ.get('NDK', '~/Android/sdk/ndk/29.0.14206865')); cc = glob.glob(ndk + '/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android33-clang')[0]
    subprocess.run([cc, '-O2', '-s', '-Wall', '-Wextra', '-Werror', '-Wno-unused-parameter', '-Wno-missing-field-initializers', '-Wno-unused-variable', '-o', d + '/push/captri',
                    os.path.join(HERE, 'learncap.c'), '-lvulkan'], check=True)
    src = os.path.join(P, 'capintr3', 'push')
    for a, b in (('captri', 'captri_gfx'), ('vadump_gfx.so', 'vadump_gfx.so'), ('fulllog_gfx.so', 'fulllog_gfx.so')): shutil.copy2(os.path.join(src, a), d + '/push/' + b)
    os.makedirs(d + '/push/stub', exist_ok=True)
    for x in ('tri.vert.spv', 'tri.frag.spv'): open(d + '/push/stub/' + x, 'wb').close()       # runcap.py check_push placeholders
    J = ['# %s (pvr/tools/learn/learn.py next): one job = one list of shaders, see README.txt' % name]
    for kind, L in (('c', S), ('g', frag)):
        for k in range(0, len(L), PER_JOB[kind]):
            f = 'L%s%02d' % (kind, k // PER_JOB[kind])
            with open('%s/push/lists/%s.txt' % (d, f), 'w') as o:
                for s in L[k:k + PER_JOB[kind]]:
                    o.write('c %s spv/%s.spv%s\n' % (s['name'], s['name'], ' f16' if s['f16'] else '') if kind == 'c'
                            else 'g %s %s tol=255 colour=0xc3965a21 dir=tex/%s\n' % (s['name'], s['args'], s['name']))
            J.append('%s plain list=lists/%s.txt dir=stub' % (f, f))
    open(d + '/jobs.txt', 'w').write('\n'.join(J) + '\n')
    open(d + '/README.txt', 'w').write(README % dict(name=name, nc=len(S), ng=len(frag), jobs=len(J) - 1, d='$PVRSP/' + os.path.relpath(d, P) if d.startswith(P) else d))


README = '''%(name)s (written by pvr/tools/learn/learn.py next, NOT run). %(nc)d compute shaders + %(ng)d fragment shaders, own synthetic GLSL, %(jobs)d jobs.
Compute (jobs Lc..): COMPILE ONLY. push/captri = pvr/tools/learn/learncap.c: comp.c up to its vkQueueSubmit, which is not in the binary
  (llvm-nm -D shows no vkQueueSubmit). The vendor driver compiles the shader and records a dispatch; the memory is dumped; nothing is submitted.
Fragment (jobs Lg..): push/captri_gfx = the captri of capintr3 with vadump_gfx.so: each one SUBMITS one small vendor draw (32x32), as in
  earlier capture batches. The picture is not checked (tol=255).
Expected per job: "RESULT LIST ... ok=N bad=0". "NOTE name exit 3" = the f16 features are missing; exit 124 = a hang, runcap.py stops.
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd %(d)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py %(d)s --phone /data/local/tmp/smelt%(name)s
Time: about 2 to 3 minutes (estimate from alusv: 25 shaders in 13 s, and about 2 s per runcap job). Not run yet, so not measured.
Compute part only: add  --jobs %(d)s/jobs_compute.txt
Afterwards, offline:  python3 pvr/tools/learn/learn.py take %(d)s
Predictions: pred.txt, frozen by pred.sha256 before any run.
'''


def predictions(d, S, MM):
    """pred.txt: every labelled op group whose bits the model (or a hypothesis of fit.predict_h) already determines"""
    n = Counter(); out = ['# predictions of learn.py next, before any run. mask = scheduling bits that depend on the neighbouring load/store (scored with the captured neighbour)',
                          '# mask bits: %s' % json.dumps({k: sorted(ctxbits(m)) for k, m in MM.items()})]
    for s in S:
        for r in records.hypo(s):
            M = MM[records.pool(r['cat']['op'])]; v, und, un, h = M.predict_h(r); und = [p for p in und if p not in ctxbits(M)]
            k = 'refused' if und or un else 'hypothesis' if h else 'model'; n[k] += 1
            out.append('%s %s %s' % (r['name'], k, ' '.join('%08x' % (v >> 32 * i & norm.W) for i in range(3)) if k != 'refused' else ','.join(un + ['u%d' % p for p in und])))
        if not s['labels']: n['no label'] += 1
    out.append('# counts %s' % dict(n)); open(d + '/pred.txt', 'w').write('\n'.join(out) + '\n')
    h = hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest(); open(d + '/pred.sha256', 'w').write(h + '  pred.txt\n')
    L = open(d + '/jobs.txt').read().splitlines(); open(d + '/jobs_compute.txt', 'w').write('\n'.join(x for x in L if not x.startswith('Lg')) + '\n')
    print('predictions', dict(n), 'pred.txt sha256', h)


# ------------------------------------------------------------------ take
def frozen(d, R, b):
    """the blind score: the words written in pred.txt before the run against the captured groups, scheduling bits masked"""
    mask = {}; pred = {}; sc = defaultdict(Counter); by = {r['name']: r for r in R}
    for x in open(d + '/pred.txt'):
        if x.startswith('# mask bits: '): mask = json.loads(x[13:])
        f = x.split()
        if x[:1] != '#' and len(f) == 5 and f[1] in ('model', 'hypothesis'): pred[f[0]] = (f[1], sum(int(w, 16) << 32 * i for i, w in enumerate(f[2:])))
    for n, (k, v) in pred.items():
        r = by.get(n)
        if r is None: sc[k]['not scorable (no dump, or another shape)'] += 1; continue
        w = [p for p in fit.BITS if (v ^ r['bits']) >> p & 1 and p not in mask.get(records.pool(r['cat']['op']), ())]
        sc[k]['wrong' if w else 'right'] += 1
        if w: print('  BLIND WRONG %s (%s) bits %s' % (n, k, w))
    for k, c in sorted(sc.items()): print('BLIND, frozen pred.txt, %s: %s, of %d predicted groups' % (k, dict(c), sum(c.values())))
    b['blind'] = {k: dict(c) for k, c in sc.items()}


def take(d):
    d = os.path.abspath(d); st = state(); b = next((x for x in st['batches'] if x['dir'] == d), None)
    if b is None: raise SystemExit('unknown batch ' + d)
    if hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest() != open(d + '/pred.sha256').read().split()[0]: raise SystemExit('pred.txt changed after it was frozen')
    was = b['taken']; b['taken'] = False; json.dump(st, open(STATE, 'w'), indent=1) if was else None
    for s in json.load(open(d + '/spec.json')):                                # controls: same op groups as the old capture
        if not s.get('old'): continue
        g = [records.FL.parts(records.FL.program(p)[0], 8)[0] for p in (os.path.join(d, 'out', s['name'] + '.bin'), os.path.join(P, 'alu/out', s['old'] + '.bin'))]
        if g[0] != g[1]: raise SystemExit('CONTROL %s differs from %s: compile-only dumps are not comparable, batch refused' % (s['name'], s['old']))
        print('control %s = %s' % (s['name'], s['old']))
    pools, pos0, _ = known(); R, pos, skip = records.learn(d); sc = defaultdict(Counter); M = {c: fit.Model(p, floats=c == 'float') for c, p in pools.items()}
    miss = []
    for r in R:
        if r['cls'] not in M: sc['no pool yet: ' + r['cls']]['refused'] += 1; continue
        v, und, un, h = M[r['cls']].predict_h(r); k = '%s, %s' % (r['cls'], 'hypothesis' if h else 'model')
        res = 'refused' if und or un else 'right' if norm.denorm(v, r['cls']) == r['words'] else 'wrong'
        sc[k][res] += 1
        if res == 'wrong': miss.append((r['name'], [p for p in fit.BITS if (v ^ r['bits']) >> p & 1]))
    print('left out / positional:', dict(skip)); frozen(d, R, b)
    for k, c in sc.items(): print('not blind, model as it is now, %s: right %d, wrong %d, refused %d' % (k, c['right'], c['wrong'], c['refused']))
    for x in miss: print('  wrong %s bits %s' % x)
    for f, x in positional(pos0 + pos).items(): print('positional %-10s %d programs, %d of the common shape (%d groups); held-out groups right/wrong/refused %s' % (f, x['programs'], x['same'], x['shape'], pos_score(x)))
    b['taken'] = True; save(st); return 0


# ------------------------------------------------------------------ report
def show(t, M, v):
    for f in sorted(t['fields'], key=lambda f: f['status']):
        vals = f['values']; sup = f['support'] if isinstance(f['support'], int) else sum(f['support'].values())
        if f['status'] != 'decoded' and not f['bits'] and not v: continue
        print('  %-8s %-9s bits %-34s %2d values, %3d captures%s%s' % (f['status'], f['field'], str([b[0] if isinstance(b, list) and len(b) == 1 else b for b in f['bits']]), len(vals), sup,
              ', %d one-difference pairs' % f['pairs'] if f.get('pairs') else '', '  | ' + '; '.join(f['why'])[:260] if f['why'] else ''))
    for p, n in t['context'].items(): print('  context  bit %d = %s (scheduling, not an operand)' % (p, n[0]))
    for p in t['unknown']:
        b = M.blame(p); print('  UNKNOWN  u%d: closest %s, contradicted by %d captures: %s' % (p, ' '.join(map(str, b[0])), b[1], ', '.join(b[2])))


def report(v=False):
    pools, pos, skip = known()
    for k, s in skip.items(): print('left out, %s: %s' % (k, dict(s)))
    for c, R in pools.items():
        cl = 'float' if 'float' in c else c; M = fit.Model(R, floats=cl == 'float'); t = M.table()
        print('\n== %s: %d distinct captured groups, %d constant bits, %d unknown bits' % (c, t['n'], t['const'], len(t['unknown']))); show(t, M, v)
        form = lambda r: (r['cat']['opcond'], r['cat']['kA'], r['cat']['kB'], r['cat']['kC'])
        runs = [('5 random folds, 3 seeds', None)] + ([('whole operand form hidden', form)] if c == 'vertex float' else [])
        for nm, key in runs:
            tot, miss = Counter(), []
            for seed in ((1, 2, 3) if key is None else (1,)):
                s, m = fit.holdout(R, key, seed=seed, cls=cl); tot += s; miss += m
            n = tot['right'] + tot['wrong'] + tot['refused']
            print('  held-out %-26s exact %d of %d, wrong %d, refused %d (a value never seen in training); bits right %.2f %%' % (nm, tot['right'], n, tot['wrong'], tot['refused'], 100 * tot['bits right'] / tot['bits']))
            for x in miss:
                if x[1] == 'wrong' or v: print('     %s %s %s %s' % x)
        if any(r['held'] for r in R):                                         # the split fixed when the captures were made
            tr = [r for r in R if not r['held']]; M2 = fit.Model(tr, floats=cl == 'float'); s, m = Counter(), []
            for r in R:
                if r['held']: fit.score(M2, r, s, m, cl)
            print('  held-out %-26s exact %d of %d, wrong %d, refused %d' % ('original held-out/blind set', s['right'], s['right'] + s['wrong'] + s['refused'], s['wrong'], s['refused']))
    for k, s in skip.items():
        for x in s:
            if 'CONTRADICTION' in x: print('\n%s: %s  (its register fields do NOT hold on every capture)' % (k, x))
    print('\n== constant operands: one code per value in every slot and stage?')
    T = defaultdict(lambda: defaultdict(list))
    for c in pools:
        if 'float' in c:
            for k, x in fit.constants(pools[c]).items():
                for a, b in x.items(): T[k][a] += [(c[:1], y[0]) for y in b]
    for k, x in sorted(T.items(), key=lambda z: float(z[0])):
        print('  %-9s %s' % (k, '; '.join('index %d %s: %s' % (a[0], 'f32' if a[1] else 'f16 %s half' % ('high' if a[2] else 'low'), ' '.join('%s.%s x%d' % (('compute', 'vertex')[s == 'v'], y, n) for (s, y), n in sorted(Counter(b).items()))) for a, b in x.items()) + ('  CONTRADICTION' if len(x) > 1 else '')))
    for f, x in positional(pos).items():
        print('\n== family %s (by position): %d programs, %d of the common shape, %d shapes' % (f, x['programs'], x['same'], x['shapes']))
        for i, M in enumerate(x['models']):
            if M and (v or any(y['field'][:3] == 'reg' and any(y['bits']) for y in M.table()['fields']) or M.table()['unknown']): print(' group %d' % i); show(M.table(), M, v)
        print('  held-out groups right/wrong/refused', pos_score(x))


def selftest():
    import copy, random
    pools, _, _ = known(); bad = 0
    for c, R in pools.items():
        k = 'float' if 'float' in c else c; n = sum(norm.denorm(r['bits'], k) != tuple(r['words']) for r in R); bad += n
        print('%s: round trip %d of %d' % (c, len(R) - n, len(R)))
    for seed in range(5):                                                      # negative control
        R = copy.deepcopy(pools['float']); rnd = random.Random(seed); lab = [(r['num'], r['src'], r['cat'], r['ctx']) for r in R]; rnd.shuffle(lab)
        for r, x in zip(R, lab): r['num'], r['src'], r['cat'], r['ctx'] = x
        d = [f['field'] for f in fit.Model(R).table()['fields'] if f['status'] == 'decoded']; s, _ = fit.holdout(R); bad += bool(d) + s['right']
        print('shuffled labels, seed %d: decoded %s, held-out exact %d of %d' % (seed, d, s['right'], len(R)))
    print('OK' if not bad else 'FAILED'); return int(bad > 0)


def defaults():
    import intr, valu
    seen, bad = Counter(), Counter()
    def add(k, g):
        g = tuple(g)
        if g and norm.cls(g) in norm.KNOWN: seen[(k, g)] += 1; bad[k] += norm.explicit_default(g)
    for spv, out in records.COMPUTE:
        for f in glob.glob(os.path.join(P, out, '*.bin')):
            c, _ = records.FL.program(f)
            for g in records.L.groups(c) if c else []: add('compute', g)
    for f in glob.glob(P + '/cap*/out/*.va.ta3d') + glob.glob(P + '/cap*/blind/out/*.va.ta3d') + glob.glob(P + '/cap2/frag/*.va.ta3d') + glob.glob(P + '/flt3/*/out/*.va.ta3d'):
        for k, h in (('vertex', valu.vprog), ('fragment', lambda x: sum((intr.load(x)[y] for y in ('perdraw', 'perpixel')), []))):
            try: G = h(f)
            except (ValueError, TypeError, IndexError, KeyError): continue
            for g in G: add(k, g)
    for k in ('compute', 'vertex', 'fragment'):
        L = [g for (a, g) in seen if a == k]; print('%s: %d distinct float/int groups (%s), %d with an explicit default word' % (k, len(L), ', '.join('%d of %d words' % (n, w) for w, n in sorted(Counter(map(len, L)).items())), bad[k]))


if __name__ == '__main__':
    a = sys.argv[1:]
    if not a or a[0] not in ('next', 'take', 'report', 'defaults', 'selftest') or a[0] == 'take' and len(a) < 2: print(__doc__); sys.exit(2)
    sys.exit({'next': lambda: next_(*a[1:2]), 'take': lambda: take(a[1]), 'report': lambda: report('-v' in a), 'defaults': defaults, 'selftest': selftest}[a[0]]())
