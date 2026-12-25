#!/usr/bin/env python3
"""The bar of the shadow run beside iOS of 571d28, a texel out of a rectangle in a pass of two colours (SMELT_UI_OWN_CLAMP=1).
usage: clampbar.py freeze DIR      DIR/pred.txt and pred.sha256      clampbar.py read RUN      the bar, RUN: a folder of shadow1/out with log.txt      clampbar.py test RUN      the reader's test, out of the log of a run with iOS's program (joint1)"""
import collections, contextlib, hashlib, io, os, re, shutil, sys, tempfile
ID = '1bbbfbe2'; LEAST, SIZES, COLOURS = 20, 3, 16; ON = 'the texel out of a rectangle with a program of our own: on'; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()
PRED = """Frozen before the library is made. What is asked: in iOS's own passes, does OUR program of 571d28 (pipeline 1bbbfbe2: a coordinate kept inside of a rectangle, one biased sample, handed on as it is, two colours) give Vulkan's picture?
WHAT IS KNOWN: its sixteen words are, all of them, the vendor's own compile of the same function in a pass of two colours (learn7 f_t2_cl_id), and iOS's live program makes the same products and roundings (judge.py). Not to be seen in the live program: out of
which bytes it has the rectangle and the bias; ours takes them where iOS's module does, bytes 192 to 207 of buffer 1 and 0 of buffer 2. No picture has shown it.
THE RUN: shadow mode, no turns, a library with SMELT_UI_OWN_CLAMP, joint1's switches and SMELT_UI_OWN_CLAMP=1; the home screen, then Settings, 240 s, SMELT_UI_EACH=40.
WHAT EARLIER RUNS HAD, with iOS's program: a pass of it is one draw into a cleared target, so its picture is that draw's alone. joint1 39 passes in 9 sizes, joint3c 40 in 6, joint4 32 in 9, all EQUAL, the poorest picture of 46 colours; most are 68x72.
PREDICTION: 30 to 40 passes, all by our program, all EQUAL, in 4 sizes or more; iOS's program stands in for none.
PASSED if all of these hold:
  1. the log says that the switch is on;
  2. at least %d passes with it by OUR program came out EQUAL with %d colours or more, in at least %d different sizes;
  3. no pass with it came out DIFFERENT or DROPPED, and none is without a verdict but the very last;
  4. iOS's program stood in for no other reason than own-texture (a texture that ours does not read, such as XR). How often is reported.
FAILED if 3 does not hold. The first such pass is dumped as bad-N; it is read before anything else runs with this switch.
SAYS NOTHING if only 1, 2 or 4 does not hold. The run is made again, not the bar.
A hang, a reboot or a lost phone ends everything, as always.
WHAT PASSED IS WORTH: 1,381 of the 135,490 fragment binds of the recording run1 (1.02 %%).
WHAT IT CANNOT SAY: that the bias comes out of the right bytes, if it is 0 in every pass or changes no level: the log does not show it, the kept dumps do. Nothing about turns, or about iOS's own images.
THE READER: %s  clampbar.py
"""


def read(run):
    S, on = {}, False
    for l in open(run + '/log.txt', errors='replace'):
        on |= ON in l; m = re.search(r'submit (\d+): (.*)', l)
        if not m: continue
        s, t = S.setdefault(int(m[1]), {}), m[2]; k = re.search(ID + r" (ours|vendor's:[^ ,]+) x\d+", t) if 'draws with OUR program' in t else None
        if k: s['by'] = k[1]
        k = re.match(r'EQUAL, \d+ pixels: (\d+) colours', t)
        if t.startswith('EQUAL'): s['verdict'], s['colours'] = 'EQUAL', int(k[1]) if k else 0
        if t.startswith('DIFFERENT') or t.startswith('DROPPED'): s['verdict'] = t.split(',')[0].split(':')[0]; s['line'] = t[:140]
        k = re.match(r'pass \d+ (\d+x\d+) ', t)
        if k: s['size'] = k[1]
    L = {n: s for n, s in S.items() if 'by' in s}; ours = {n: s for n, s in L.items() if s['by'] == 'ours'}; why = collections.Counter(s['by'].split(':', 1)[1] for s in L.values() if s['by'] != 'ours')
    good = {n: s for n, s in ours.items() if s.get('verdict') == 'EQUAL' and s['colours'] >= COLOURS}; sizes = {s.get('size') for s in good.values()} - {None}; bad = {n: s for n, s in ours.items() if s.get('verdict') not in (None, 'EQUAL')}; none = [n for n, s in ours.items() if 'verdict' not in s and n != max(S)]
    print("switch on: %s; passes with it: %d, by our program %d; of those EQUAL with %d colours or more %d (at least %d), in %d sizes (at least %d); EQUAL with fewer colours %d; not equal %d; without a verdict %d; by iOS's program: %s" % (on, len(L), len(ours), COLOURS, len(good), LEAST, len(sizes), SIZES,
        sum(s.get('verdict') == 'EQUAL' for s in ours.values()) - len(good), len(bad), len(none), dict(why) or 'none'))
    for n, s in list(bad.items())[:5]: print('   submit %d, %s: %s' % (n, s.get('size'), s['line']))
    if bad or none: print('FAILED'); return 1
    if not on or len(good) < LEAST or len(sizes) < SIZES or set(why) - {'own-texture'}: print('SAYS NOTHING'); return 2
    print('PASSED'); return 0


def test(run):
    L = open(run + '/log.txt', errors='replace').read().split('\n'); was = ID + " vendor's:own-unseen"; ok = []; at = [i for i, l in enumerate(L) if was in l and 'draws with OUR program' in l]; num = lambda i: re.search(r'submit (\d+):', L[i])[1]; mine = {num(i) for i in at}; mid = num(at[len(at) // 2])
    def case(name, want, change, first='smelt-hybrid: ui: own: ' + ON + ', in shadow mode alone'):
        t = tempfile.mkdtemp(); X = [first] + [l.replace(was, ID + ' ours') for l in L]; Y = change(list(X)); open(t + '/log.txt', 'w').write('\n'.join(Y)); s = io.StringIO()
        if name != 'as if ours had drawn it' and Y == X: raise SystemExit('the case changes nothing: ' + name)
        with contextlib.redirect_stdout(s): read(t)
        shutil.rmtree(t); r = s.getvalue().strip().split('\n'); ok.append(r[-1] == want); print('%-66s %s: %s' % (name, 'as it must be' if ok[-1] else 'WRONG', r[-1])); return r
    line = lambda l, ns: (m := re.search(r'submit (\d+):', l)) and m[1] in ns
    def verdict(ns, to): return lambda X: [re.sub(r'(submit \d+: )EQUAL,', lambda m: m[1] + to, l) if line(l, ns) else l for l in X]
    print(case('as if ours had drawn it', 'PASSED', lambda X: X)[0]); case('one pass different', 'FAILED', verdict({mid}, 'DIFFERENT, 3 of 1224 pixels,')); case('one pass dropped', 'FAILED', verdict({mid}, 'DROPPED: smelt,')); case('one pass without a verdict', 'FAILED', lambda X: [l for l in X if not (line(l, {mid}) and ': EQUAL,' in l)])
    other = next(n for n in (re.search(r'submit (\d+): EQUAL', l) for l in L) if n and n[1] not in mine)[1]; case('another program\'s pass different: not this bar\'s affair', 'PASSED', verdict({other}, 'DIFFERENT, 3 of 1224 pixels,'))
    case('the switch not on', 'SAYS NOTHING', lambda X: X[1:]); case("iOS's program in every pass", 'SAYS NOTHING', lambda X: [l.replace(ID + ' ours', was) for l in X]); case('one of them refused for its sums', 'SAYS NOTHING', lambda X: [l.replace(ID + ' ours', ID + " vendor's:own-path") if line(l, {mid}) else l for l in X])
    case('one source that ours does not read', 'PASSED', lambda X: [l.replace(ID + ' ours', ID + " vendor's:own-texture") if line(l, {mid}) else l for l in X]); few = {num(i) for i in at[:LEAST - 1]}; case('one pass too few', 'SAYS NOTHING', lambda X: [l for l in X if not line(l, mine - few)])
    case('all of one size', 'SAYS NOTHING', lambda X: [re.sub(r'(pass \d+ )\d+x\d+ ', r'\g<1>34x36 ', l) if line(l, mine) else l for l in X]); case('pictures of few colours', 'SAYS NOTHING', lambda X: [re.sub(r'pixels: \d+ colours', 'pixels: 3 colours', l) if line(l, mine) else l for l in X])
    print('ALL %d AS THEY MUST BE' % len(ok) if all(ok) else 'THE READER IS WRONG'); return not all(ok)


def freeze(d):
    os.makedirs(d, exist_ok=True); shutil.copy2(os.path.abspath(__file__), d); open(d + '/pred.txt', 'w').write(PRED % (LEAST, COLOURS, SIZES, sha(os.path.abspath(__file__)))); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(d + '/pred.txt')); print(open(d + '/pred.sha256').read().strip()); return 0


if __name__ == '__main__':
    A = sys.argv[1:]; F = dict(read=read, test=test, freeze=freeze)
    if len(A) != 2 or A[0] not in F: raise SystemExit(__doc__)
    sys.exit(F[A[0]](os.path.abspath(A[1])))
