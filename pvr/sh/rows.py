#!/usr/bin/env python3
"""rows.py ROWS [KEPT]: the row of render passes that one turn could cover, over a recording (SHARED-TARGETS.md, "The row on paper").
ROWS: the output of platform's `ui_census ... --rows`. KEPT: a line `began draws frame kept` for each pass, kept 1 if one of the last 32 shapes has it.
A row: render passes between two events, encoders of another kind, or a command buffer's ends. Prints counts and names only."""
import sys, collections, statistics as st
SINCE = 1245
# Two answers of the census that are the Mac's device profile's (runtime-floor.json: 128 bytes of push constants, few formats) and not the phone's: no log of a run has a ui-push refusal, and kinds1
# (2026-12-24) drew 103 passes with variable_blur_frag, the one that "has fields in a parameter block", all EQUAL; path_rect, the most frequent one without a push block, is in every joint run.
NOT_THE_PHONES = {'ui-push: no push block', 'ui-push: fields in a parameter block'}
P, B = {}, collections.OrderedDict()
for l in open(sys.argv[1]):
    q = l.rstrip('\n').split('\t')
    if q[0] == 'PASS': P[int(q[1])] = dict(frame=int(q[2]), draws=int(q[3]), tri=int(q[4]), target=q[5], load=int(q[6]), host=q[7] == 'host', why=set(x for x in q[8].split('|') if x))
    elif q[0] == 'BUFFER': B.setdefault(q[1], []).extend(q[2].split(' '))
K = {int(a): (int(d), int(f), int(k)) for a, d, f, k in (l.split() for l in open(sys.argv[2]))} if len(sys.argv) > 2 else {}
bad = [n for n, (d, f, _) in K.items() if n not in P or (P[n]['draws'], P[n]['frame']) != (d, f)]
print(len(P), 'passes,', len(B), 'command buffers;', len(K), 'passes with a word on kept shapes,', len(bad), 'of them not the same pass in both')
if len(bad) > len(K) // 100: raise SystemExit('the two readers do not count alike')
isp = lambda x: x[0] == 'p' and x[1:].isdigit() and int(x[1:]) in P
def rows(o):
    row, out = [], []
    for x in o + ['end']:
        if isp(x): row.append(int(x[1:]))
        else:
            if row: out.append((row, x))
            row = []
    return out
chain = lambda n: ' 512x224 ' in P[n]['target'] and ' L6 ' in P[n]['target']
def why(n, most):
    w = {x for x in P[n]['why'] if x not in NOT_THE_PHONES | {'(has a depth attachment)', 'ui-limit: triangles'}}
    if P[n]['tri'] > most: w.add('more than %d triangles' % most)
    return w
# What a pass costs our CPU in us, medians of the phone by draws (landing/row/cost.py joint1 joint3c, turns.py step3k; the lower of the two where both have it):
# up to so many draws; make and check; slot, write, before the kick; copies as step3k had them
COST = [(1, 408, 296, 1037), (5, 336, 200, 1037), (15, 606, 451, 1037), (40, 1016, 464, 1286), (80, 4102, 2438, 1286), (10**9, 3636, 491, 1286)]
WARM = 848 / 1806                            # making and checking the same pass on a thread that ran 11 ms before, against one that had slept 99 (step3j, step4d); laid on writing too: supposed
ONCE = 450 + 100 + 550                        # once a row: the ask, the wait for the one before, the first kick with the GPU asleep
def cost(row, how):
    t = ONCE
    for n in row:
        make, write, copies = next(c[1:] for c in COST if P[n]['draws'] <= c[0]); kept = K.get(n, (0, 0, 0))[2]
        if how == 'warm': make, write = make * WARM, write * WARM
        t += 35 + (make + write + copies if how == 'step3k' else make + write + 130 if how == 'short' else make / 10 + 60 + 40 + 36 if kept else make + write + 40)
    return t
def table(name, some):
    R = [(r, e) for o in some for r, e in rows(o) if not all(P[n]['host'] for n in r)]; L = [len(r) for r, _ in R]; n = sum(L); D = sum(P[x]['draws'] for r, _ in R for x in r)
    print('\n== %s: %d command buffers, %d rows of %d passes; rows a buffer %.2f; length median %d, mean %.1f, longest %d; ended by %s' % (name, len(some), len(R), n, len(R) / len(some), st.median(L), n / len(R), max(L), dict(collections.Counter(e for _, e in R))))
    for most in (1000, 4000, 10**9):
        ok = [r for r, _ in R if not any(why(x, most) for x in r)]; C = collections.Counter(); alone = collections.Counter()
        for r, _ in R:
            w = set().union(*[why(x, most) for x in r]); C.update(w)
            if len(w) == 1: alone.update(w)
        print('  up to %s triangles: %d of %d rows whole (%.1f %%), with %.1f %% of the passes' % (most if most < 10**9 else 'any number of', len(ok), len(R), 100 * len(ok) / len(R), 100 * sum(map(len, ok)) / n))
        for w, c in C.most_common(6): print('      %4d rows broken by %s, %d by that alone' % (c, w, alone[w]))
    print('  rows with a pass the Mac\'s profile cannot judge, taken for whole:', sum(any(NOT_THE_PHONES & P[x]['why'] for x in r) for r, _ in R), '; which:', dict(collections.Counter(w for r, _ in R for x in r for w in NOT_THE_PHONES & P[x]['why'])))
    big = sorted((P[x]['tri'] for r, _ in R for x in r), reverse=True); print('  most triangles in a pass:', big[0], '; passes over 1000:', sum(t > 1000 for t in big), ', over 2000:', sum(t > 2000 for t in big), ', over 4000:', sum(t > 4000 for t in big))
    print('  passes by draws: ' + ', '.join('%s %.0f %%' % (k, 100 * sum(a <= P[x]['draws'] <= b for r, _ in R for x in r) / n) for k, a, b in (('0-1', 0, 1), ('2-5', 2, 5), ('6-15', 6, 15), ('16-40', 16, 40), ('41-80', 41, 80), ('more', 81, 10**9))))
    if K: print('  kept shapes have %.1f %% of the passes, %.1f %% of the draws' % (100 * sum(K.get(x, (0, 0, 0))[2] for r, _ in R for x in r) / n, 100 * sum(P[x]['draws'] * K.get(x, (0, 0, 0))[2] for r, _ in R for x in r) / D))
    F = collections.defaultdict(list)
    for r, _ in R: F[P[r[0]]['frame']].append(r)
    q = lambda v, p: v[min(len(v) - 1, int(p * len(v)))]
    print('  presents with such rows %d, rows in one median %d, passes in one median %d' % (len(F), st.median(len(v) for v in F.values()), st.median(sum(map(len, v)) for v in F.values())))
    for how, what in (('step3k', 'as step3k ran'), ('short', "with a7648's short copies"), ('kept', 'kept jobs, buffers in place'), ('warm', 'the same, thread kept warm')):
        a = sorted(cost(r, how) / 1000 for r, _ in R); f = sorted(sum(cost(r, how) for r in v) / 1000 for v in F.values())
        print('  CPU, %-28s a row: median %.1f ms, 90 %% %.1f; a present: median %.1f, 90 %% %.1f; presents under 8.3 ms: %.0f %%' % (what, st.median(a), q(a, .9), st.median(f), q(f, .9), 100 * sum(x < 8.3 for x in f) / len(f)))
    big = [cost([x], 'kept') - ONCE for r, _ in R for x in r]; rest = [c for (x, c) in zip((x for r, _ in R for x in r), big) if not K.get(x, (0, 0, 0))[2]]
    print('  of the kept way\'s passes, those that are made anew are %.0f %% and take %.0f %% of the time' % (100 * len(rest) / len(big), 100 * sum(rest) / sum(big)))
    return R
ui = [o for o in B.values() if any(isp(x) and P[int(x[1:])]['frame'] >= SINCE and not P[int(x[1:])]['host'] for x in o)]
R = table('Settings: with the chain of 512x224', [o for o in ui if any(isp(x) and chain(int(x[1:])) for x in o)]); table('all of the UI part', ui)
O = collections.Counter(' | '.join(P[n]['target'].split(' ', 1)[-1] + (' loads' if P[n]['load'] == 1 else '') for n in r) for r, _ in R)
print('\n%d orders in Settings; the most frequent:' % len(O)); [print('  %d x %s' % (c, o[:900])) for o, c in O.most_common(3)]
