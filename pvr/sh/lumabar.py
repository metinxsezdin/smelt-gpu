#!/usr/bin/env python3
"""The bar of luma_boost's shadow run beside iOS (SMELT_UI_OWN_LUMA=1).
usage: lumabar.py freeze DIR      DIR/pred.txt and pred.sha256      lumabar.py read RUN      the bar, RUN: a folder of shadow1/out with log.txt      lumabar.py test RUN      the reader's test, out of the log of a run with iOS's program (joint1)"""
import collections, contextlib, hashlib, io, os, re, shutil, sys, tempfile
ID = 'ee0ec3ac'; LEAST, SETS = 40, 4; ON = "iOS's luma_boost with a program of our own: on"; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()
PRED = """Frozen before the library is made. What is asked: in iOS's own passes, does OUR program of luma_boost (pipeline ee0ec3ac) give Vulkan's picture? What a single picture can say is said: lumapic, 2026-12-25, 0 of 1,357,200 pixels differ from iOS's
program over 16 draws. This run asks the rest: iOS's own constants, curve and passes, our data and entry made while iOS runs, and other programs of ours beside it.
THE RUN: shadow mode, no turns, joint1's switches and SMELT_UI_OWN_LUMA=1; the home screen, then Settings, 240 s or more, as joint1.
WHAT EARLIER RUNS HAD, with iOS's program: one draw of it in a pass, always 780x1740; own8 30 passes, own9 (Settings) 40, own10 145, joint1 (home, then Settings) 81; all 296 EQUAL, in 293 of them the pass changed pixels.
PASSED if all of these hold:
  1. the log says that the switch is on;
  2. at least %d passes with luma_boost by OUR program came out EQUAL and changed pixels (half of joint1's 81), of at least %d kinds (joint1 had 12), a kind being the set of pipelines in the pass;
  3. no pass with it came out DIFFERENT or DROPPED, and none is without a verdict but the very last;
  4. the vendor's program stood in its place for no other reason than own-texture (a curve that is not R8, such as XR). How often is reported.
FAILED if 3 does not hold. The pass's other programs of ours are named with it, for the difference may be theirs: then the same pass, dumped as bad-N, is sent once with luma_boost ours alone and once without, before anything is said about it.
SAYS NOTHING if only 1, 2 or 4 does not hold. The run is made again, not the bar.
A hang, a reboot or a lost phone ends everything, as always.
WHAT IT CANNOT SAY: how much of a picture the boost itself changed. The log counts the pixels the whole pass changed. By iOS's constants and curve in the recorded passes (a = .049 or .050, one curve) the boost moves 157 to 169 of the 256 greys, so a
picture with colours in it shows it. After the run the kept dumps are read: a draw whose a or c is 0 there takes its pass out of the count, and is reported.
THE READER: %s  lumabar.py
"""


def read(run):
    S, on = {}, False
    for l in open(run + '/log.txt', errors='replace'):
        on |= ON in l; m = re.search(r'submit (\d+): (.*)', l)
        if not m: continue
        s, t = S.setdefault(int(m[1]), {}), m[2]; k = re.search(r'(?:no mark|as they were\)); (.*)', t) if 'draws with OUR program' in t else None
        if k: s['set'] = tuple(sorted(re.sub(r' x\d+$', '', x) for x in k[1].split(', ')))
        if t.startswith('EQUAL'): s['verdict'] = 'EQUAL'
        if t.startswith('DIFFERENT') or t.startswith('DROPPED'): s['verdict'] = t.split(',')[0].split(':')[0]
        k = re.match(r'the pass changed (\d+) pixels', t)
        if k: s['changed'] = int(k[1])
    L = {n: s for n, s in S.items() if any(x.startswith(ID) for x in s.get('set', ()))}; ours = {n: s for n, s in L.items() if ID + ' ours' in s['set']}; why = collections.Counter(x.split(':', 1)[1] for s in L.values() for x in s['set'] if x.startswith(ID + " vendor's:"))
    good = {n: s for n, s in ours.items() if s.get('verdict') == 'EQUAL' and s.get('changed', 0) > 0}; kinds = {tuple(x.split(' ')[0] for x in s['set']) for s in good.values()}; bad = {n: s for n, s in ours.items() if s.get('verdict') not in (None, 'EQUAL')}; none = [n for n, s in ours.items() if 'verdict' not in s and n != max(S)]
    print('switch on: %s; passes with luma_boost: %d, by our program %d; of those EQUAL with changed pixels %d (at least %d), of %d kinds (at least %d); EQUAL that say nothing %d; not equal %d; without a verdict %d; by the vendor\'s program: %s' % (on, len(L), len(ours), len(good), LEAST, len(kinds), SETS, sum(s.get('verdict') == 'EQUAL' for s in ours.values()) - len(good), len(bad), len(none), dict(why) or 'none'))
    for n, s in list(bad.items())[:5]: print('   submit %d %s; programs of ours beside it: %s' % (n, s['verdict'], [x.split(' ')[0] for x in s['set'] if x.endswith(' ours') and not x.startswith(ID)] or 'none'))
    if bad or none: print('FAILED'); return 1
    if not on or len(good) < LEAST or len(kinds) < SETS or set(why) - {'own-texture'}: print('SAYS NOTHING'); return 2
    print('PASSED'); return 0


def test(run):
    L = open(run + '/log.txt', errors='replace').read().split('\n'); was = ID + " vendor's:own-compile"; ok = []; at = [i for i, l in enumerate(L) if was in l and 'draws with OUR program' in l]; num = lambda i: re.search(r'submit (\d+):', L[i])[1]
    def case(name, want, change, first='smelt-hybrid: ui: own: ' + ON + ', in shadow mode alone'):
        t = tempfile.mkdtemp(); X = [first] + [l.replace(was, ID + ' ours') for l in L]; X = change(X) or X; open(t + '/log.txt', 'w').write('\n'.join(X)); s = io.StringIO()
        with contextlib.redirect_stdout(s): read(t)
        shutil.rmtree(t); r = s.getvalue().strip().split('\n'); ok.append(r[-1] == want); print('%-66s %s: %s' % (name, 'as it must be' if ok[-1] else 'WRONG', r[-1])); return r
    def verdict(n, to): return lambda X: [l.replace('submit %s: EQUAL,' % n, 'submit %s: %s' % (n, to)) if 'submit %s: EQUAL,' % n in l else l for l in X]
    mid = num(at[len(at) // 2])
    print(case('joint1, as if ours had drawn it', 'PASSED', lambda X: X)[0]); case('one pass different', 'FAILED', verdict(mid, 'DIFFERENT, 3 of 1357200 pixels,')); case('one pass dropped', 'FAILED', verdict(mid, 'DROPPED: smelt,')); case('one pass without a verdict', 'FAILED', lambda X: [l for l in X if 'submit %s: EQUAL' % mid not in l])
    case('the switch not on', 'SAYS NOTHING', lambda X: X, 'nothing'); case("iOS's program in every pass", 'SAYS NOTHING', lambda X: [l.replace(ID + ' ours', was) for l in X]); case('one of them refused for its sums', 'SAYS NOTHING', lambda X: [l.replace(ID + ' ours', ID + " vendor's:own-path") if 'submit %s:' % mid in l else l for l in X])
    case('one curve that is not R8', 'PASSED', lambda X: [l.replace(ID + ' ours', ID + " vendor's:own-texture") if 'submit %s:' % mid in l else l for l in X]); case('too few', 'SAYS NOTHING', lambda X: X[:at[LEAST - 2] + 12]); case('no pass changed a pixel', 'SAYS NOTHING', lambda X: [re.sub(r'the pass changed \d+ pixels', 'the pass changed 0 pixels', l) for l in X])
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


def freeze(d):
    os.makedirs(d, exist_ok=True); shutil.copy2(os.path.abspath(__file__), d); open(d + '/pred.txt', 'w').write(PRED % (LEAST, SETS, sha(os.path.abspath(__file__)))); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(d + '/pred.txt')); print(open(d + '/pred.sha256').read().strip()); return 0


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(read=read, test=test, freeze=freeze)
    if len(A) != 2 or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1])))
