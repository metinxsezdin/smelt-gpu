#!/usr/bin/env python3
"""Learn the USC encodings from the phone's vendor compiler in a loop (pvr/SOLVER-NOTES.md, "Learn loop").

  learn.py next [DIR]     write the next batch package from what the solver cannot decide yet (default $PVRSP/learnN)
  learn.py take DIR       read a finished batch (DIR/out): controls first, then the score of the predictions the model
                          froze in pred.txt before the run, then add it to the known captures
  learn.py report [-v]    per pool and field: decoded / partial / unknown, values, captures, contradictions, held-out scores
  learn.py backtest       every capture set predicted from the earlier ones; fails on a wrong model prediction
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
PER_JOB = {'c': 24, 't': 24, 'g': 5, 'v': 5, 'p': 12, 'f': 12}     # 30 s per runcap job; learn2 file times: 0.4 s per compute shader, 1.3 s per compile-only graphics program (4 of them), 4 s per draw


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
    v, s = records.vertex(); skip['vertex'] = s; v += [r for r in R if r.get('pool') == 'vertex float']
    pools = {c: fit.dedupe([r for r in R if (r.get('pool') or r['cls']) == c]) for c in ('float', 'int', 'cvt', 'sfu', 'float, 24 registers', 'float, shared operands')}; pools['vertex float'] = fit.dedupe(v)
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
            v, und, un = M.predict(r); un = un or M.small and M.small; b = norm.norm(g)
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
            m = MM[records.pool(r['cat']['op'])]; v, und, un = m.predict(r); o += un + ['u%d' % p for p in und if p not in ctxbits(m)] + [x for x in m.basis(r) if x[:3] != 'pool']
        return sorted(set(o))
    solved = set(); fams = defaultdict(list)                     # families whose every capture is labelled and predicted from covered ground
    for c, R in pools.items():
        m = fit.Model(R, floats='float' in c)
        for r in R:
            if r['set'] == 'learn': v, u, n_, b_ = m.predict_h(r); fams[r['name'].split('#')[0]].append(not (u or n_ or b_) or c == 'float, shared operands')
    fam = {x['name']: x['fam'] for b in st['batches'] if b['taken'] for x in json.load(open(b['dir'] + '/spec.json'))}; byf = defaultdict(list)
    for x, ok in fams.items(): byf[fam.get(x)].append(all(ok))
    solved = {f for f, k in byf.items() if f and all(k)} - {fam[p['name']] for p in pos if p['name'] in fam}
    done = [x for b in st['batches'] for x in json.load(open(b['dir'] + '/spec.json')) if not x['name'].startswith('ctl_') and not x.get('old')]; had = {x['name'] for x in done}
    S, empty = gen.choose(undecided, solved, seen_weights(M), done, seed=6 + n); frag, vert = [], None
    if not done: frag, vert = gen.fragments()                    # first round only: later rounds prefer compile-only shaders
    frag += [x for x in S if x['kind'] in 'vp']; S = [x for x in S if x['kind'] in 'ct']
    if n == 2: frag += gen.probes(json.load(open(P + '/cap13/spec.json')))
    if n == 3: frag += gen.frag3() + gen.vert3()                 # compile only, shown equal to drawn captures in round 2
    if n == 4: frag += gen.frag4() + gen.vert4()
    if n == 5: frag += gen.frag5()
    if n == 6: frag += gen.frag6()
    if n == 7: frag += gen.frag7(); S = [s for s in S if s['name'].startswith('ctl_')]      # small: one question
    if n == 8: frag += gen.frag8(); S = [s for s in S if s['name'].startswith('ctl_')]      # fragments only
    if n == 9:                                                   # programs nobody has looked at, for the decoder of fragments (gen9f) and of vertex programs (gen9v)
        import gen9f, gen9v
        frag += gen9f.frag9() + [dict(x, kind='p', fam='v9_' + x['name'].split('_')[1], vars={}, attrs={}, held=gen9f.held(x['name']), pred=None, twin=None, old=None, target=9) for x in gen9v.vertex9()]
        S = [s for s in S if s['name'].startswith('ctl_')]
    empty += sorted({x['fam'] for x in frag if x['name'] in had}); frag = [x for x in frag if x['name'] not in had]
    if empty: print('still open, but every shader of the template was captured; needs a new template in gen.py:', ', '.join(empty))
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/push/lists')
    bad = gen.compile_all(S + frag, d + '/push', vert)
    shutil.move(d + '/push/src', d + '/src')
    if bad: print('COMPILE FAILURES:', *bad[:10], sep='\n  '); return 1
    package(d, name, S, frag)
    predictions(d, S, MM, frag)
    json.dump(S + frag, open(d + '/spec.json', 'w'), indent=0)
    st['batches'].append(dict(name=name, dir=d, taken=False, shaders=len(S) + len(frag))); save(st)
    why = Counter((s['why'].split(':')[0] if s['why'][:4] == 'open' else s['why'].split(' ')[0]) for s in S + frag)
    k = Counter(s['kind'] for s in S + frag)
    print('%s: %d compute + %d texture compute (compile only), %d graphics (compile only), %d vendor draws, %d jobs' % (d, k['c'], k['t'], k['p'] + k['f'], k['v'] + k['g'], len(open(d + '/jobs.txt').read().split('\nL')) - 1), dict(why))
    return 0


def package(d, name, S, frag):
    """runcap.py layout: push/captri = learncap.c, captri_stop + vastop.so = compile-only graphics, captri_gfx / captri_v = the captri
    builds of capintr3 / cap13 with the dump libraries they were used with"""
    ndk = os.path.expanduser(os.environ.get('NDK', '~/Android/sdk/ndk/29.0.14206865')); cc = glob.glob(ndk + '/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android33-clang')[0]
    W = [cc, '-O2', '-s', '-Wall', '-Wextra', '-Werror'] + ['-Wno-' + x for x in ('unused-parameter', 'missing-field-initializers', 'unused-variable', 'unused-but-set-variable', 'unused-function', 'unused-value')]
    for a in (['captri', 'learncap.c', '-lvulkan'], ['captri_stop', 'captri_stop.c', '-lvulkan', '-lm', '-DSRC="../../captri6.c"'], ['captri_fstop', 'captri_stop.c', '-lvulkan', '-lm', '-DSRC="../../captri12x.c"'], ['vastop.so', 'vastop.c', '-shared', '-fPIC']):
        subprocess.run(W + ['-o', d + '/push/' + a[0], os.path.join(HERE, a[1])] + a[2:], check=True)
        nm = subprocess.run([os.path.dirname(cc) + '/llvm-nm', '-D', d + '/push/' + a[0]], capture_output=True, text=True, check=True).stdout
        if 'vkQueueSubmit' in nm: raise SystemExit(a[0] + ' can submit')
    for a, b in (('capintr3/push/captri', 'captri_gfx'), ('cap13/push/captri', 'captri_v'), ('capintr3/push/vadump_gfx.so', 'vadump_gfx.so'), ('capintr3/push/fulllog_gfx.so', 'fulllog_gfx.so')):
        if b[-3:] != '.so' and not any(s['kind'] in 'gv' for s in S): continue      # nothing that can submit in a compile-only package
        shutil.copy2(os.path.join(P, a), d + '/push/' + b)
    os.makedirs(d + '/push/stub', exist_ok=True)
    for x in ('tri.vert.spv', 'tri.frag.spv'): open(d + '/push/stub/' + x, 'wb').close()       # runcap.py check_push placeholders
    J = ['# %s (pvr/tools/learn/learn.py next): one job = one list of shaders, see README.txt' % name]; ALL = S + frag; k = Counter(s['kind'] for s in ALL)
    for kind in 'ctfpvg':
        L = [s for s in ALL if s['kind'] == kind]
        for i in range(0, len(L), PER_JOB[kind]):
            f = 'L%s%02d' % (kind, i // PER_JOB[kind])
            with open('%s/push/lists/%s.txt' % (d, f), 'w') as o:
                for s in L[i:i + PER_JOB[kind]]:
                    if kind in 'ct': o.write('%s %s spv/%s.spv%s\n' % (kind, s['name'], s['name'], ' f16' if s['f16'] else ''))
                    else: o.write('%s %s %s tol=255 colour=%s dir=tex/%s\n' % (kind, s['name'], s['args'] if 'args' in s else 'vb=1 vcomp=4 vpush=1 a2=1', '0xc3965a21' if kind in 'gf' else '0xc3965a80', s['name']))
            J.append('%s plain list=lists/%s.txt dir=stub' % (f, f))
    open(d + '/jobs.txt', 'w').write('\n'.join(J) + '\n')
    sec = 0.4 * (k['c'] + k['t']) + 0.7 * (k['p'] + k['f']) + 4 * (k['v'] + k['g']) + 10                         # learn3: 147 compute 0.4 s, 159 graphics 0.65 s each, job starts included; 175 s in all
    open(d + '/README.txt', 'w').write(README % dict(c0=(lambda n: 'After the run, before the score:  grep -l "C0ONLY" out/*.out | wc -l  must print %d (shaders whose other targets are masked off; needs independentBlend).\n' % n if n else '')(sum('c0only=1' in s.get('args', '') for s in ALL)), name=name, c=k['c'], t=k['t'], p=k['p'] + k['f'], v=k['v'] + k['g'], jobs=len(J) - 1, d='$PVRSP/' + os.path.relpath(d, P) if d.startswith(P) else d, sec='%d:%02d' % divmod(round(sec), 60)))
    if name == 'learn7': open(d + '/README.txt', 'a').write(BAR7)
    if name == 'learn8': open(d + '/README.txt', 'a').write(BAR8 % dict(lr=sum('dyn=2' in s.get('args', '') for s in frag), tgt=sum('tgt=' in s.get('args', '') for s in frag)))
    if name == 'learn9': open(d + '/README.txt', 'a').write(BAR9 % dict(lr=sum('dyn=2' in s.get('args', '') for s in frag), f=sum(s['kind'] == 'f' for s in frag), v=sum(s['kind'] == 'p' for s in frag), held=sum(s['held'] for s in frag)))
    print('estimated run time %d:%02d min' % divmod(round(sec), 60))


README = '''%(name)s (written by pvr/tools/learn/learn.py next, NOT run). Own synthetic GLSL, %(jobs)d jobs.
COMPILE ONLY, nothing is submitted: %(c)d compute (Lc), %(t)d compute with textures (Lt), %(p)d graphics shaders (Lf fragment, Lp vertex).
  The programs end where comp.c / captri6.c / captri12x.c would call vkQueueSubmit; that symbol is in none of push/captri, captri_stop,
  captri_fstop (checked at build). Such dumps equal drawn captures (4 vertex programs in learn2, 3 fragment programs in learn3); Lf starts with 3 controls.
VENDOR DRAWS (one small 32x32 draw each, picture not checked): %(v)d.
Per job: "RESULT LIST ... ok=N bad=0". "NOTE name ..." = that shader did not compile or a feature is missing; the list goes on. A hang ends the
  job with exit 124 and runcap.py stops.
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd %(d)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py %(d)s --phone /data/local/tmp/smelt%(name)s
Time: about %(sec)s min, from learn3 (306 shaders in 2:55 min).
Afterwards, offline:  python3 pvr/tools/learn/learn.py take %(d)s
%(c0)sPredictions: pred.txt, frozen by pred.sha256 before any run. FRAG lines are whole programs, open bits of the write word ignored (exact.*: every bit compared). A miss that differs
  only in the registers the vendor's DMA fills is counted as wrong and named ("the uniforms' registers only").
'''

BAR7 = '''
Round 7: colour 0's tile word. f_t2 / f_t3: RGBA16F (and R32F) behind colour 0, pass made with vkCmdBeginRendering: word 2 instead of 0. f_t1: colour 0 alone, word 0.
Before the score:  grep -l "^DYN " out/*.out  must name every job with f_t shaders, or the passes were not what they are for.
THE BAR, fixed before the run:
  1. fragment hypothesis:exact.tile2 and state.tile2: every one right, no bit masked. Then the compiler takes tile word 2 for these write words, by setting bit 18.
  2. fragment hypothesis:exact.tile0 and state.tile0: every one right (the control: dynamic rendering alone changes nothing).
  One miss of either, also one in bit 9 alone, and the compiler goes on refusing tile word 2 by name; the captures are then read for a new rule, which needs its own blind round.
  3. "not scorable" counts as a miss. f_t4 (two RGBA16F behind) has no prediction and counts for nothing.
'''


BAR8 = '''
Round 8. Groups, what each is for, and THE BAR, fixed before the run. Shares are of the 135,490 recorded binds, fragment program only; a group not
  scored is captured to be read and counts for nothing.
  exact.premul2 (4)   s.rgb * (s.a * x + y) * z, s.a at tile word 2. All right: 1,338 binds (1.0 %%) more, the flag being the draw's x and y.
  exact.read2 (10)    colour 0 read in place and written at tile word 2: the captured programs of learn3 and learn4 with rev3(2) at bit 13 of the read word and bit
                      18 of the write word, nothing else. (11 more, f_ro_*, have the other form of the read word: captured to be read.) All right: the read's tile field and local read are settled for the general path (27,762 binds, 20.5 %%, need it).
  exact.dither2 (8)   the dither's steps at tile word 2, blended and not (12,964 binds, 9.6 %%, need the last ones). All right: only bit 18 changes there too.
  state.*             temporaries, 0xed word 2, iterators of premul2 and dither2: all as at tile word 0.
  One miss in a group, also in one bit, and that group's rule stays out of the compiler. "Not scorable" is a miss.
  Not scored: path (13 shaders, plain and added; 24,712 binds, 18.2 %%), blit, rgba16f and colour1, arith, live, logic, convert.
Before the score:  grep -l "LOCAL READ on" out/*.out | wc -l  must print %(lr)d; grep -l "^TGT " out/*.out | wc -l  must print %(tgt)d.
If dynamicRenderingLocalRead is missing the shaders with dyn=2 say FAIL ... -8; each shader is a process of its own, so the list goes on. (On this Mac no driver has the
  feature: that path was tried with the check left out, all 29 reach the end. capui1's r_dyn2 asked the phone's driver for it the same way and got it.)
'''


BAR9 = '''
Round 9: %(f)d fragment and %(v)d vertex programs for the decoders (gen9f.py, gen9v.py). No program is predicted; what is frozen before the score is the DECODER.
  Half of them (%(held)d, first hex digit of sha256(name) odd: `held` in spec.json) are only scored: nobody prints or reads them before the frozen decoder has.
Before the score:  grep -l "LOCAL READ on" out/*.out | wc -l  must print %(lr)d.
Shaders with square roots, reciprocals and random arithmetic may give infinities: nothing is drawn, so nothing can come of it.
'''


MUL = ((0x84000685,), (0x04000685, 0x00400808, 0x80000500), (0x04000695, 0x80400808), (0x04800695, 0x00400808, 0x80000500))       # compiler varying.rs MUL_GROUP


def frame(at):
    """per-pixel program predicted for a product shader of gen.frag3 without a texture: (kind, words) or None. Model: the
    move and the splat multiply forms the compiler already matches to captures. Hypothesis: one uniform per channel (the b27 groups
    behind the no_perspective start word: what the compiler emits for colour x half); colour times uniform with a moved
    alpha = the same start word and multiply groups, the f32 -> high-half move of register 3 (as after a texture sample)"""
    if at.get('v') != '1' or at.get('s') != '-' or at['k'] == 'h' or at['alpha'] == 'one': return None
    if at['k'] == '-': return 'model', [0x2000188c, 0xa1000090, 0x800101dc, 0x0000029c, 0x80040000, 0x8012686a, 0x8000031c]
    g = [list(x) for x in MUL]
    for c, bits in enumerate(((), (22,), (32,), (22, 32))):
        for p in bits: g[c][p // 32] |= 1 << p % 32
    if at['k'] == 'v':                                          # one uniform per channel: A = channel (b27)
        if at['alpha'] != 'k': return None
        for c, bits in enumerate(((), (6,), (12,), (6, 12))):
            for p in bits: g[c][0] |= 1 << p
    if at['alpha'] == 'k': return ('hypothesis' if at['k'] == 'v' else 'model'), [0xa0001a0c] + sum(g, []) + [0x800101dc, 0x80126c6a, 0x8000031c]
    return 'hypothesis', [0xa0001a0c] + sum(g[:3], []) + [0x04a2ce13, 0x00400a08, 0x80000500, 0x800101dc, 0x80126c6a, 0x8000031c]


BIAS, REGA = (10, 8, 11, 6, 12), (6, 12, 20, 19, 29)           # register of a biased sample's bias (word 1), register in slot A: weights 1, 2, 4, 8, 16


def mulreg(w):
    """register in slot A of a float multiply group's first word, or None"""
    return sum((w >> b & 1) << i for i, b in enumerate(REGA)) if w & 0x80 and w & 0x3f in (0x05, 0x15) and not w & 0x4000 else None


def saturated(G):
    """The rule of learn5, FAILED there (34 of 35, 19 of 22); kept for its predictions, see refined(). (Read from 19 twins of learn4): the program of the same shader on a target with premultiplied over.
    Every float group with an f16 result (an output half; temporaries are f32) gets the saturate bit, except a moved constant and a
    copy of a saturated result; the write word changes as 80126c6a -> f4b22c6a. Known not to follow it: a sample or a varying moved to
    the output (another shape), an alpha of constant 1.0 (blending is off), an output that was clamped before"""
    out, sat = [], set(); field = lambda b, F: sum((b >> p & 1) << i for i, p in enumerate(F))
    for x in G:
        x = tuple(x); b = norm.norm(x) if norm.cls(x) == 'float' else None
        if b is None or b >> 3 & 1: out.append(x); continue
        if x[0] & 0x2083 == 3 and (x[0] & 15 == 7 or field(b, (14, 21, 25, 27)) in sat and not b >> 26 & 1): out.append(x); continue
        if b >> 75 & 1: sat.add(field(b, (4, 16, 24)))
        out.append(norm.denorm(b | 1 << 75, 'float'))
    return [list(x) for x in out[:-2]] + [[out[-2][0] ^ 0x74a04000], list(out[-1])]


def refined(G, mv=0):
    """CANDIDATE rule (fits the 69 blended pairs of learn4 and learn5 that keep their structure, after the fact; not confirmed; NOT for a texture sample
    that is moved whole to the output, s.rgba or s.aaaa: all six such pairs are other programs): the program of the same shader on a
    target with premultiplied over. mv: the channels moved unchanged come from a varying although the program samples a texture.
    1. a float group with an f16 result that computes gets the saturate bit;
    2. a moved texture channel gets it; a moved varying, a constant and a copy of a value that was saturated before do not;
    3. one value on all four outputs: the second packed copy is another group;
    4. the write word gets the blend bits, unless alpha is the constant 1.0: then blending is off."""
    out, sat, opaque = [], set(), False; field = lambda b, F: sum((b >> p & 1) << i for i, p in enumerate(F))
    varying = mv or not any(x[0] & 0x3f == 0x3e for x in G)
    for x in G:
        x = tuple(x); b = norm.norm(x) if norm.cls(x) == 'float' else None
        if b is None: out.append(x); continue
        if x[0] == 0x0080ae1b and out[-1][0] == 0x0000ae0b: out.append(norm.denorm(0x04828e1b | (0x00400808 | x[1] & 0x200) << 32 | 0x400 << 64, 'float')); continue
        if b >> 3 & 1:                                             # an f32 result (a temporary) or a packed copy
            if x[0] & ~0x00800010 != 0x0000ae0b: (sat.add if b >> 75 & 1 else sat.discard)(field(b, (4, 16, 24, 33)))
            out.append(x); continue
        mov, const = x[0] & 0x2083 == 3, x[0] & 15 == 7
        opaque |= x == (0x0a028e17, 0x00400808, 0x80008500) or x[0] == 0x0a828e17
        if mov and (const or varying or field(b, (14, 21, 25, 27)) in sat): out.append(x); continue
        if b >> 75 & 1: sat.add(field(b, (4, 16, 24)))
        out.append(norm.denorm(b | 1 << 75, 'float'))
    return [list(x) for x in out[:-2]] + [[out[-2][0] ^ (0 if opaque else 0x74a04000)], list(out[-1])]


def rule_hash():
    """of the text of refined() in this file"""
    s = open(os.path.abspath(__file__)).read(); i = s.index('\ndef refined('); return hashlib.sha256(s[i:s.index('\n\n\n', i)].encode()).hexdigest()


def program(p):
    """the whole per-pixel program of a dump up to its end group, also when it is longer than intr.load reads -> groups"""
    import frag_fields as FF
    B = FF.load_dump(p); at = FF.usc(FF.words(B, FF.PP_DOUTU, 2)[0])
    w = next(w for w in (FF.words(B, at, k) for k in range(512, 0, -8)) if w)
    return [list(g) for g in FF.groups(w[:w.index(0x8000031c) + 1])]


def edited(p):
    """the program a fragment spec predicts: its learn capture with the named fields rewritten, nothing else -> words"""
    put = lambda w, bits, v: sum(1 << b for i, b in enumerate(bits) if v >> i & 1) | w & ~sum(1 << b for b in bits)
    g = program(os.path.join(P, p['base'] + '.va.ta3d'))
    if p.get('smooth'): g[0][0] |= 1 << 16 | 1 << 20               # perspective iteration (rule I1)
    if 'bias' in p: x = next(x for x in g if x[0] & 0x3f == 0x3e); x[1] = put(x[1], BIAS, p['bias'])
    if 'A' in p:                                                  # the last four multiplies, one per channel
        M = [x for x in g if mulreg(x[0]) is not None][-4:]
        if len(M) != 4: raise SystemExit('four multiplies expected in ' + p['base'])
        for x, a in zip(M, p['A']): x[0] = put(x[0], REGA, a)
    if p.get('sat'): g = saturated(g)
    if 'refined' in p: g = refined(g, **p['refined'])
    if p.get('read') == 2:                                        # colour 0 read in place at tile word 2: the field of isel::tile_read_word, rev3(offset) at bit 13
        r = [x for x in g if len(x) == 1 and x[0] & ~0x1100 == 0x802008ac]
        if len(r) != 1: raise SystemExit('not one read of tile word 0: ' + p['base'])
        r[0][0] |= 2 << 13
    if p.get('tile') == 2:                                        # colour 0 at tile word 2 instead of 0: bit 18 of the one write word
        if g[-2][0] >> 18 & 1 or len(g[-2]) != 1: raise SystemExit('not one write to tile word 0: ' + p['base'])
        g[-2][0] |= 1 << 18
    if p.get('blend'): g[-2][0] ^= 0x74a04000                      # as 80126c6a -> f4b22c6a and 8012686a -> f4b2286a (capbl, capbl2)
    return [w for x in g for w in x]


def usc_state(p):
    """what else the per-pixel program needs besides its words, addresses left out: temps, 0xed entry word 2, iterator words"""
    import frag_fields as FF
    B = FF.load_dump(p); e = FF.words(B, 0xed00000d10, 4); d = FF.words(B, 0xda00000000 + ((e[0] & 0x7fffffff) << 4), 2)
    if FF.words(B, FF.PP_DOUTU, 2) != d: raise ValueError('entry 0xd1 is not the per-pixel program\'s')
    it = FF.words(B, 0xda00000000 + e[3], 8) if e[3] else []; n = next((i + 1 for i in range(1, len(it), 2) if it[i] >> 31), len(it))
    return [d[1], e[2]] + it[:n]


def registers_only(got, want):
    """does a missed whole program differ only in where the vendor put the uniforms (slot A of the multiplies, the bias register)?"""
    if len(got) != len(want): return False
    for i, (a, b) in enumerate(zip(got, want)):
        m = sum(1 << x for x in REGA) if mulreg(a) is not None and mulreg(b) is not None else sum(1 << x for x in BIAS) if i and got[i - 1] & 0x3f == 0x3e and not got[i - 1] >> 31 else 0
        if (a ^ b) & ~m: return False
    return True


def predictions(d, S, MM, frag=()):
    """pred.txt: every labelled op group: 'model' (inside the captured domain), 'hypothesis' (put together from parts) or
    'refused' with the reason. Alternatives separated by | are the vendor's free choices, see records.claims"""
    n = Counter(); out = ['# predictions of learn.py next, before any run. NAME KIND word0 word1 word2 [| other operand order] (end bits cleared, dropped default words filled in)',
                          '# mask bits: %s' % json.dumps({k: sorted(ctxbits(m)) for k, m in MM.items()})]
    for s in S:
        if not s.get('labels'): n['no label'] += 1; continue
        for name, V in records.claims(s):
            words, kinds, why = [], set(), []
            for r in V:
                M = MM[records.pool(r['cat']['op'])]; v, und, un, base = M.predict_h(r); und = [p for p in und if p not in ctxbits(M)]
                kinds.add('refused' if und or un else 'hypothesis' if base else 'model'); why += un + ['u%d' % p for p in und] + base
                words.append(' '.join('%08x' % (v >> 32 * i & norm.W) for i in range(3)))
            k = 'refused' if 'refused' in kinds else 'hypothesis' if 'hypothesis' in kinds else 'model'
            if '#' in name or len(s['labels']) == 1 or s.get('multi'): n[k] += 1                # a packed alternative is not a second claim
            out.append('%s %s %s' % (name, k, ' | '.join(sorted(set(words))) if k != 'refused' else '; '.join(sorted(set(map(str, why))))))
    for s in frag:
        x = ('hypothesis:' + s['pred']['kind'], edited(s['pred'])) if s.get('pred') else frame(s['attrs']) if s['fam'] == 'f_prod' else None
        if s.get('twin'): t = s['twin']; n['twin ' + t['kind']] += 1; out.append('TWIN %s %s %s mv=%d' % (s['name'], t['of'], t['kind'], t['mv']))
        if x: n['fragment ' + x[0]] += 1; out.append('FRAG %s %s %s' % (s['name'], x[0], ' '.join('%08x' % w for w in x[1])))
    for s in frag:
        if s.get('pred') and '.' in s['pred']['kind'] and s['pred']['kind'][:6] == 'exact.':
            if s['pred']['kind'] == 'exact.read2': continue        # the entry of a program that reads in place is not looked at
            n['state'] += 1; out.append('STATE %s state.%s %s' % (s['name'], s['pred']['kind'][6:], ' '.join('%08x' % w for w in usc_state(os.path.join(P, s['pred']['base'] + '.va.ta3d')))))
    if any(s.get('twin') for s in frag): out.append('# rule %s = sha256 of the source of learn.py refined(), applied to the captured twin of every TWIN line' % rule_hash())
    out.append('# counts %s' % dict(n)); open(d + '/pred.txt', 'w').write('\n'.join(out) + '\n')
    h = hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest(); open(d + '/pred.sha256', 'w').write(h + '  pred.txt\n')
    L = open(d + '/jobs.txt').read().splitlines(); open(d + '/jobs_compute.txt', 'w').write('\n'.join(x for x in L if x[:2] not in ('Lg', 'Lv')) + '\n')
    print('predictions', dict(n), 'pred.txt sha256', h)


# ------------------------------------------------------------------ take
def frozen(d, R, b):
    """the blind score: the words written in pred.txt before the run against the captured groups, scheduling bits masked"""
    mask = {}; pred = {}; sc = defaultdict(Counter); by = {r['name']: r for r in R}
    for x in open(d + '/pred.txt'):
        if x.startswith('# mask bits: '): mask = json.loads(x[13:])
        f = x.split()
        if f[:2] == ['#', 'rule'] and f[2] != rule_hash(): raise SystemExit('refined() is not the rule that was frozen')
        if f[:1] == ['TWIN']:                                    # the frozen rule on the captured unblended twin
            k = 'twin ' + f[3]; m = lambda L: L[:-2] + [w & ~0x00f17f00 for w in L[-2:-1]] + L[-1:]
            try: got, off = [program(os.path.join(d, 'out', x + '.va.ta3d')) for x in f[1:3]]
            except Exception: sc[k]['not scorable (no dump, or another shape)'] += 1; continue
            got, want = [m([w for g in x for w in g]) for x in (got, refined(off, mv=int(f[4][3:])))]
            sc[k]['right' if got == want else 'wrong'] += 1
            if got != want: print('  BLIND WRONG %s (%s) %d words, captured %d' % (f[1], k, len(want), len(got)))
            continue
        if f[:1] == ['STATE']:                                   # temps, 0xed word 2, iterators
            try: got = usc_state(os.path.join(d, 'out', f[1] + '.va.ta3d'))
            except Exception: sc[f[2]]['not scorable (no dump, or another shape)'] += 1; continue
            sc[f[2]]['right' if got == [int(w, 16) for w in f[3:]] else 'wrong'] += 1
            if got != [int(w, 16) for w in f[3:]]: print('  BLIND WRONG STATE %s: %s' % (f[1], ' '.join('%08x' % w for w in got)))
            continue
        if f[:1] == ['FRAG']:                                    # whole per-pixel program; open bits of the write word (INTR-NOTES 11) ignored
            p = os.path.join(d, 'out', f[1] + '.va.ta3d'); k = 'fragment ' + f[2]
            try: got = [w for g in program(p) for w in g]
            except Exception: sc[k]['not scorable (no dump, or another shape)'] += 1; continue
            want = [int(w, 16) for w in f[3:]]; m = (lambda L: L) if ':exact.' in f[2] else lambda L: L[:-2] + [w & ~0x00f17f00 for w in L[-2:-1]] + L[-1:]
            sc[k]['right' if m(got) == m(want) else 'wrong'] += 1
            if m(got) != m(want): print('  BLIND WRONG %s (%s) %d words, captured %d%s' % (f[1], k, len(want), len(got), ', the uniforms\' registers only' if registers_only(m(got), m(want)) else ''))
            continue
        if x[:1] != '#' and len(f) > 4 and f[1] in ('model', 'hypothesis'):
            pred[f[0]] = (f[1], [sum(int(w, 16) << 32 * i for i, w in enumerate(y.split())) for y in x.split(None, 2)[2].split('|')])
    packed = {n for n in pred if n + '#0' in pred}
    for n, (k, vs) in pred.items():
        r = by.get(n)
        if n in packed and r is None or n[-2:] in ('#0', '#1') and n[:-2] in packed and by.get(n[:-2]) and n[-1] == '1': continue      # one of the two shapes came
        if r is None and n[-2:] == '#0' and n[:-2] in packed and by.get(n[:-2]): continue
        if r is None: sc[k]['not scorable (no dump, or another shape)'] += 1; continue
        w = min(([p for p in fit.BITS if (v ^ r['bits']) >> p & 1 and p not in mask.get(records.pool(r['cat']['op']), ())] for v in vs), key=len)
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
        if not s.get('old') or s['kind'] != 'c': continue
        g = [records.FL.parts(records.FL.program(p)[0], 8)[0] for p in (os.path.join(d, 'out', s['name'] + '.bin'), os.path.join(P, 'alu/out', s['old'] + '.bin'))]
        if g[0] != g[1]: raise SystemExit('CONTROL %s differs from %s: compile-only dumps are not comparable, batch refused' % (s['name'], s['old']))
        print('control %s = %s' % (s['name'], s['old']))
    for s in json.load(open(d + '/spec.json')):
        if s['kind'] == 'f' and s.get('old'):
            import intr
            try: same = intr.load(os.path.join(d, 'out', s['name'] + '.va.ta3d')) == intr.load(os.path.join(P, s['old'] + '.va.ta3d'))
            except Exception as e: same = 'no program found (%s)' % type(e).__name__
            print('compile-only fragment %s: same programs as the drawn capture: %s' % (s['name'], same))
        if s['kind'] == 'p' and s.get('old'):
            import valu
            try: same = valu.vprog(os.path.join(d, 'out', s['name'] + '.va.ta3d')) == valu.vprog(os.path.join(P, s['old'] + '.va.ta3d'))
            except Exception as e: same = 'no program found (%s)' % type(e).__name__
            print('compile-only graphics %s: same vertex program as the drawn capture: %s' % (s['name'], same))
    pools, pos0, _ = known(); R, pos, skip = records.learn(d); sc = defaultdict(Counter); M = {c: fit.Model(p, floats='float' in c) for c, p in pools.items()}
    miss = []
    for r in R:
        c = r.get('pool') or r['cls']
        if c not in M: sc['no pool yet: ' + c]['refused'] += 1; continue
        v, und, un, h = M[c].predict_h(r); k = '%s, %s' % (c, 'hypothesis' if h else 'model')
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
    for x in M.clash: print('  NOT TOLD APART (same group up to registers, scheduling and unknown bits): %s' % ' / '.join(x))
    for p in t['unknown']:
        b = M.blame(p); print('  UNKNOWN  u%d: closest %s, contradicted by %d captures: %s' % (p, ' '.join(map(str, b[0])), b[1], ', '.join(b[2])))


def domain(R):
    """where the rules of this pool hold: per form (operation, operand kinds, modifiers) the captures and distinct registers"""
    F = defaultdict(list)
    for r in R: F[r['form']].append(r)
    n = lambda L, x: len({r['num'][x] for r in L if x in r['num']})
    good = {f: L for f, L in F.items() if len(L) >= fit.MIN_SEEN}
    print('  domain: %d forms with %d or more captures (distinct registers per slot): %s' % (len(good), fit.MIN_SEEN, '; '.join('%s x%d (%s)' % (f, len(L), ' '.join('%s%d' % (x, n(L, x)) for x in 'DABC' if n(L, x))) for f, L in sorted(good.items()))))
    print('  open, form captured once: %s' % (', '.join(sorted(f for f in F if f not in good)) or 'none'))


def order():
    """the capture sets in the order they were made: name -> loader of labelled records"""
    old = [('alu', [0]), ('flt', [2]), ('flt2 fit', [3]), ('flt2 blind', [4]), ('alu_sv', [1])]
    out = [(n, lambda i=i: [r for k in ('float', 'int') for r in records.compute(k, [records.COMPUTE[j] for j in i])[0] if (r['cls'] == 'int') == (k == 'int')]) for n, i in old]
    return out + [(b['name'], lambda b=b: records.learn(b['dir'])[0]) for b in state()['batches'] if b['taken']]


def backtest():
    """every capture set predicted from the sets made before it: a wrong model prediction means that something was called
    known that was not. Exit 1 if there is one."""
    have, bad = [], 0
    for n, load in order():
        new = load(); T = Counter(); miss = []
        for c in sorted({r.get('pool') or r['cls'] for r in new}):
            tr = fit.dedupe([r for r in have if (r.get('pool') or r['cls']) == c])
            if not tr or 'shared' in c: T['refused'] += sum((r.get('pool') or r['cls']) == c for r in new); continue
            M = fit.Model(tr, floats='float' in c)
            for r in new:
                if (r.get('pool') or r['cls']) == c: fit.score(M, r, T, miss, 'float' if 'float' in c else c)
        if have: print('%-11s after %4d groups: model %d right, %d WRONG; hypothesis %d right, %d wrong; refused %d' % (n, len(have), T['model right'], T['model wrong'], T['hypothesis right'], T['hypothesis wrong'], T['refused']))
        for x in miss:
            if x[1][:5] == 'model': print('    MODEL WRONG %s bits %s' % (x[0], x[2])); bad += 1
        b = next((b for b in state()['batches'] if b['name'] == n), None)
        if b: x = refreeze(b, have); print('    the same for its pred.txt, written again by the present solver from those groups: %s' % x); bad += x.get('model WRONG', 0)
        have += new
    tr, s = records.vertex(); M = fit.Model([r for r in tr if not r['held']]); T, miss = Counter(), []
    for r in tr:
        if r['held']: fit.score(M, r, T, miss)
    bad += T['model wrong']; print('vertex blind set after its fit set:', dict((k, v) for k, v in T.items() if 'bits' not in k)); return int(bad > 0)


def refreeze(b, have):
    """the predictions `next` would freeze today for a finished batch, given only the captures from before it -> score"""
    MM = {k: fit.Model(fit.dedupe([r for r in have if (r.get('pool') or r['cls']) == k]), floats=k == 'float') for k in ('float', 'cvt')}; T = Counter(); by = {r['name']: r for r in records.learn(b['dir'])[0]}
    for s in json.load(open(b['dir'] + '/spec.json')):
        if not s.get('labels'): continue
        for name, V in records.claims(s):
            if '#' not in name and len(s['labels']) > 1: continue
            res = []; g = by.get(name)
            for r in V:
                M = MM[records.pool(r['cat']['op'])]; v, und, un, base = M.predict_h(r); mask = ctxbits(M)
                k = 'refused' if un or [p for p in und if p not in mask] else 'hypothesis' if base else 'model'
                res.append((k, g is not None and not [p for p in fit.BITS if (v ^ g['bits']) >> p & 1 and p not in mask]))
            k = max((x[0] for x in res), key=('model', 'hypothesis', 'refused').index)
            T[k + ('' if k == 'refused' else ' not scorable' if g is None else ' right' if any(x[1] for x in res) else ' WRONG')] += 1
    return dict(T)


def report(v=False):
    pools, pos, skip = known()
    for k, s in skip.items(): print('left out, %s: %s' % (k, dict(s)))
    for c, R in pools.items():
        cl = 'float' if 'float' in c else c; M = fit.Model(R, floats=cl == 'float'); t = M.table()
        if 'shared' in c: print('\n== %s: %d groups. The vendor keeps operands of neighbouring groups in internal registers here (bits 34-37, 54, 67, 73, 76); optional for an encoder, not solved' % (c, len(R))); continue
        print('\n== %s: %d distinct captured groups, %d constant bits, %d unknown bits' % (c, t['n'], t['const'], len(t['unknown']))); show(t, M, v)
        line = lambda s: 'model %d right, %d WRONG; hypothesis %d right, %d wrong; refused %d' % tuple(s[k] for k in ('model right', 'model wrong', 'hypothesis right', 'hypothesis wrong', 'refused'))
        tot = Counter()
        for seed in (1, 2, 3): tot += fit.holdout(R, None, seed=seed, cls=cl)[0]
        print('  held-out, 5 random folds x 3 seeds: ' + line(tot))
        s, m = fit.holdout(R, lambda r: r['prog'], cls=cl); print('  held-out, a whole program shape hidden: ' + line(s))
        if v: [print('     %s %s %s %s' % x) for x in m]
        domain(R)
    for k, s in skip.items():
        for x in s:
            if 'CONTRADICTION' in x: print('\n%s: %s  (its register fields do NOT hold on every capture)' % (k, x))
    print('\n== constant operands: one code per value in every slot and stage?')
    T = defaultdict(lambda: defaultdict(list)); lit = set()
    for c in pools:
        if 'float' in c:
            for r in pools[c]:                                       # not a table entry: bit 15 clear = a register the driver filled
                if r['src'].get('A', '')[:2] == 'K:' and not r['bits'] >> 15 & 1: lit.add(r['src']['A'][2:])
            for k, x in fit.constants(pools[c]).items():
                for a, b in x.items(): T[k][a] += [(c[:1], y[0]) for y in b]
    for k, x in sorted(T.items(), key=lambda z: (z[0][-1:] == 'h', float(z[0].rstrip('h')))):
        print('  %-9s %s' % (k, '; '.join('index %d %s: %s' % (a[0], 'f32' if a[1] else 'f16 %s half' % ('high' if a[2] else 'low'), ' '.join('%s.%s x%d' % (('compute', 'vertex')[s == 'v'], y, n) for (s, y), n in sorted(Counter(b).items()))) for a, b in x.items()) + ('  (not in the table: loaded into this register)' if k in lit else '  CONTRADICTION' if len(x) > 1 else '')))
    print('\n== families without slot labels (solved by position; too few captures of one shape = open)')
    for f, x in positional(pos).items():
        big = [i for i, M in enumerate(x['models']) if M and not M.small and x['same'] >= 8]
        print('  %-9s %2d programs, %d of the common shape (%d groups), %d shapes%s' % (f, x['programs'], x['same'], x['shape'], x['shapes'], '' if big else ': open'))
        for i, M in enumerate(x['models']):
            if M and (v or i in big): print('   group %d' % i); show(M.table(), M, v)


def selftest():
    import copy, random
    pools, _, _ = known(); bad = 0
    for c, R in pools.items():
        k = 'float' if 'float' in c else c; n = sum(norm.denorm(r['bits'], k) != tuple(r['words']) for r in R); bad += n
        print('%s: round trip %d of %d' % (c, len(R) - n, len(R)))
    for seed in range(5):                                                      # negative control
        R = copy.deepcopy(pools['float']); rnd = random.Random(seed); lab = [(r['num'], r['src'], r['cat'], r['ctx']) for r in R]; rnd.shuffle(lab)
        for r, x in zip(R, lab): r['num'], r['src'], r['cat'], r['ctx'] = x
        d = [f['field'] for f in fit.Model(R).table()['fields'] if f['status'] == 'decoded']; s, _ = fit.holdout(R); bad += bool(d) + s['model right'] + s['hypothesis right']
        print('shuffled labels, seed %d: decoded %s, held-out exact %d of %d' % (seed, d, s['model right'] + s['hypothesis right'], len(R)))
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
    if not a or a[0] not in ('next', 'take', 'report', 'defaults', 'selftest', 'backtest') or a[0] == 'take' and len(a) < 2: print(__doc__); sys.exit(2)
    sys.exit({'next': lambda: next_(*a[1:2]), 'take': lambda: take(a[1]), 'report': lambda: report('-v' in a), 'defaults': defaults, 'selftest': selftest, 'backtest': backtest}[a[0]]())
