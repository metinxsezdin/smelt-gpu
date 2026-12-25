#!/usr/bin/env python3
"""The bar of the shadow run beside iOS of the four rims (SMELT_UI_OWN_RIMS=1) and of edr_scale (SMELT_UI_OWN_EDR=1), each judged by itself.
usage: rimedrbar.py freeze DIR      DIR/pred.txt and pred.sha256      rimedrbar.py read RUN      the bar, RUN: a folder of shadow1/out with log.txt      rimedrbar.py test RUN      the reader's test, out of the log of a run with iOS's programs (joint1)"""
import collections, contextlib, hashlib, io, os, re, shutil, sys, tempfile
# name: (pipelines, the switch's line in the log, passes at least, kinds at least, the only reasons for iOS's program)
WHAT = {'rims': (('a36a4177', '7ce1a09a'), "iOS's four rims with programs of our own: on", 10, 3, {'own-condition'}), 'edr_scale': (('e24709f7',), "iOS's edr_scale with a program of our own: on", 40, 4, {'own-texture', 'own-address'})}; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()
PRED = """Frozen before the run. What is asked: in iOS's own passes, do OUR programs of iOS's four rims (pipelines a36a4177, along a box, and 7ce1a09a, along its corners) and of edr_scale (e24709f7) give Vulkan's picture? Each of the two is judged by itself.
WHAT IS KNOWN, 2026-12-25: rimpic3, a recorded pass of iOS's and 16 draws, and edrpic, 16 draws: 0 of 1,357,200 pixels differ from iOS's programs in either. This run asks the rest: data and entry made while iOS runs, iOS's own constants and tables, and the
other programs of ours beside them.
THE RUN: ownrims1, shadow mode, no turns, library run-1b166dd, joint1's switches with SMELT_UI_OWN_RIMS=1 and SMELT_UI_OWN_EDR=1, 240 s ON THE HOME SCREEN ALONE: no app is opened, the pages are swiped to and fro. The user has nothing to open; the page with the
widgets must be there, as it was in every run so far.
WHY THE HOME SCREEN: the rims are the glass round the home screen's widgets. In runs that go on to Settings they come almost only until then: joint1 11 passes, joint3c 17, joint4 3, ownluma1 9. Most of them have one shape, and that is nowhere near the 40 passes of a shape
that SMELT_UI_EACH lets through. own9, Settings alone: 5. edr_scale comes in both: joint1 81 passes, 72 of them on the home screen, joint3c 80 and 60, own9 40. All EQUAL with iOS's programs.
PREDICTION: rims 20 to 45 passes, every one with both programs ours, all EQUAL, iOS's program standing in for none; edr_scale 60 to 90 passes, all ours, all EQUAL, iOS's program standing in for none.
PASSED, for each by itself, if all of these hold:
  1. the log says that its switch is on;
  2. enough passes with it by OUR program came out EQUAL and changed pixels: rims at least %d, in each of them BOTH pipelines by our programs, of at least %d kinds; edr_scale at least %d, of at least %d kinds. A kind is the set of pipelines in the pass (joint1: rims 6, edr_scale 12);
  3. no pass with it by our program came out DIFFERENT or DROPPED, and none is without a verdict but the very last;
  4. iOS's program stood in for no other reason than: rims own-condition (constants that ours is not for), edr_scale own-texture or own-address (another noise, tables that end too early). How often is reported.
FAILED if 3 does not hold. A pass with both that is DIFFERENT fails both, until the dumped pass (bad-N) is read; the other programs of ours in it are named.
SAYS NOTHING if only 1, 2 or 4 does not hold. The run is made again for that one, not the bar.
A hang, a reboot or a lost phone ends everything, as always.
WHAT PASSED IS WORTH, of run1's 135,490 fragment binds: the rims 3,965 (2.93 %%), edr_scale 1,876 (1.38 %%).
WHAT IT CANNOT SAY: how many of a pass's changed pixels are the rims' or edr_scale's: the log counts the whole pass. edr_scale writes every pixel of its draw anew. The rims change their own edge alone; in rimpic3 iOS's recorded pair changed 12,398 pixels.
THE READER: %s  rimedrbar.py
"""


def parse(run):
    S, on = {}, set()
    for l in open(run + '/log.txt', errors='replace'):
        on |= {k for k, w in WHAT.items() if w[1] in l}; m = re.search(r'submit (\d+): (.*)', l)
        if not m: continue
        s, t = S.setdefault(int(m[1]), {}), m[2]
        if 'draws with OUR program' in t: s['by'] = dict(re.findall(r"([0-9a-f]{8}) (ours|vendor's:[^ ,]+) x\d+", t))
        if t.startswith('EQUAL'): s['verdict'] = 'EQUAL'
        if t.startswith('DIFFERENT') or t.startswith('DROPPED'): s['verdict'] = t.split(',')[0].split(':')[0]; s['line'] = t[:120]
        k = re.match(r'the pass changed (\d+) pixels', t)
        if k: s['changed'] = int(k[1])
    return S, on


def read(run):
    S, on = parse(run); R = {}
    for name, (ids, _, least, kinds, may) in WHAT.items():
        L = {n: s for n, s in S.items() if set(ids) & set(s.get('by', {}))}; ours = {n: s for n, s in L.items() if any(s['by'].get(i) == 'ours' for i in ids)}; whole = {n: s for n, s in ours.items() if all(s['by'].get(i) == 'ours' for i in ids)}
        why = collections.Counter(s['by'][i].split(':', 1)[1] for s in L.values() for i in ids if s['by'].get(i, 'ours') != 'ours'); good = {n: s for n, s in whole.items() if s.get('verdict') == 'EQUAL' and s.get('changed', 0) > 0}; k = len({tuple(sorted(s['by'])) for s in good.values()})
        bad = {n: s for n, s in ours.items() if s.get('verdict') not in (None, 'EQUAL')}; none = [n for n, s in ours.items() if 'verdict' not in s and n != max(S)]
        print("%s: switch on: %s; passes with it %d, by our program %d; EQUAL with changed pixels%s %d (at least %d), of %d kinds (at least %d); not equal %d; without a verdict %d; by iOS's program: %s" % (name, name in on, len(L), len(ours), ' and both ours' if len(ids) > 1 else '', len(good), least, k, kinds, len(bad), len(none), dict(why) or 'none'))
        for n, s in list(bad.items())[:4]: print('   submit %d: %s; programs of ours beside it: %s' % (n, s['line'], [i for i, b in s['by'].items() if b == 'ours' and i not in ids] or 'none'))
        R[name] = 'FAILED' if bad or none else 'SAYS NOTHING' if name not in on or len(good) < least or k < kinds or set(why) - may else 'PASSED'
    for name, v in R.items(): print('%s %s' % (name, v))
    return 0 if set(R.values()) == {'PASSED'} else 1


def test(run):
    L = open(run + '/log.txt', errors='replace').read().split('\n'); ok = []; S, _ = parse(run); every = {i for w in WHAT.values() for i in w[0]}; of = {k: [str(n) for n, s in S.items() if set(w[0]) & set(s.get('by', {}))] for k, w in WHAT.items()}
    ours = [re.sub(r"\b(%s) vendor's:[^ ,]+" % '|'.join(every), r'\1 ours', l) if 'draws with OUR program' in l else l for l in L]; head = ['smelt-hybrid: ui: own: ' + w[1] + ', in shadow mode alone' for w in WHAT.values()]; inside = lambda l, ns: (m := re.search(r'submit (\d+):', l)) and m[1] in ns
    def case(name, rims, edr, change=lambda X: X, same=False):
        t = tempfile.mkdtemp(); X = head + ours; Y = change(list(X)); open(t + '/log.txt', 'w').write('\n'.join(Y)); s = io.StringIO()
        if Y == X and not same: raise SystemExit('the case changes nothing: ' + name)
        with contextlib.redirect_stdout(s): e = read(t)
        shutil.rmtree(t); r = s.getvalue().strip().split('\n'); fine = r[-2:] == ['rims ' + rims, 'edr_scale ' + edr] and (e == 0) == (rims == edr == 'PASSED'); ok.append(fine); print('%-74s %s: %s' % (name, 'as it must be' if fine else 'WRONG', ', '.join(r[-2:]))); return r
    verdict = lambda ns, to: lambda X: [re.sub(r'(submit \d+: )EQUAL,', lambda m: m[1] + to, l) if inside(l, ns) else l for l in X]; back = lambda i, why, ns=None: lambda X: [l.replace(i + ' ours', i + " vendor's:" + why) if ns is None or inside(l, ns) else l for l in X]
    P, N, F = 'PASSED', 'SAYS NOTHING', 'FAILED'; a, b = of['rims'][3], of['edr_scale'][30]; drop = lambda ns: lambda X: [l for l in X if not inside(l, ns)]
    r = case('as if ours had drawn them', P, P, same=True); print('   ' + '\n   '.join(r[:2]))
    case('a pass with rims different', F, P, verdict({a}, 'DIFFERENT, 3 of 1357200 pixels,')); case('a pass with edr_scale different', P, F, verdict({b}, 'DIFFERENT, 3 of 1357200 pixels,')); case('a pass with rims dropped', F, P, verdict({a}, 'DROPPED: smelt,'))
    case('a pass with edr_scale without a verdict', P, F, lambda X: [l for l in X if not (inside(l, {b}) and ': EQUAL,' in l)]); other = next(str(n) for n, s in S.items() if s.get('verdict') == 'EQUAL' and not every & set(s.get('by', {}))); case("another program's pass different", P, P, verdict({other}, 'DIFFERENT, 3 of 1224 pixels,'))
    case("the rims' switch not on", N, P, lambda X: X[1:]); case("edr_scale's switch not on", P, N, lambda X: X[:1] + X[2:]); case("the corners by iOS's program everywhere", N, P, back('7ce1a09a', 'own-condition')); case('one box refused for its sums', N, P, back('a36a4177', 'own-path', {a})); case('one box whose constants ours is not for', P, P, back('a36a4177', 'own-condition', {a}))
    case('one edr_scale with short tables', P, P, back('e24709f7', 'own-address', {b})); case('one edr_scale that did not compile', P, N, back('e24709f7', 'own-edr', {b})); case('nine passes with rims', N, P, drop(set(of['rims'][9:]))); case('39 passes with edr_scale', P, N, drop(set(of['edr_scale'][39:]) - set(of['rims'])))
    case('no pass changed a pixel', N, N, lambda X: [re.sub(r'the pass changed \d+ pixels', 'the pass changed 0 pixels', l) for l in X]); case('all rims in one kind of pass', N, P, lambda X: [re.sub(r'(draws with OUR program.*?; )[^;]*$', r'\1a36a4177 ours x2, 7ce1a09a ours x2', l) if inside(l, set(of['rims'])) and 'draws with OUR program' in l else l for l in X])
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


def freeze(d):
    os.makedirs(d, exist_ok=True); shutil.copy2(os.path.abspath(__file__), d); open(d + '/pred.txt', 'w').write(PRED % (*WHAT['rims'][2:4], *WHAT['edr_scale'][2:4], sha(os.path.abspath(__file__)))); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(d + '/pred.txt')); print(open(d + '/pred.sha256').read().strip()); return 0


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(read=read, test=test, freeze=freeze)
    if len(A) != 2 or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1])))
