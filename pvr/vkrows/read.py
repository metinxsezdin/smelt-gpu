#!/usr/bin/env python3
"""read.py LOG: vkrows' rows by the bars of README.txt, which were frozen before the run. read.py --test: the reader against logs made up here.

A row counts if: it is not of round 0; every fence had its time; the last submit had returned 50 us and more before the plug ended (so all of it waited in the queue); no pass ended before the plug;
and the clock was the same before and after it and is the clock most rows had. A pass's price in a row: (the row's end - the plug's end) / 6. Arms are compared round by round (a round holds
each arm once), and the difference is the median over the rounds that have both. Slope: (six passes - one) / 5, of the arms that have rows of one, also round by round."""
import re, sys, collections, statistics as st

NEED = 5  # rounds that a figure needs, of 8

def parse(text):
    rows = []
    for l in text.splitlines():
        m = re.match(r'row: round (\d+) arm (\w) size (\S+) n (\d+) loops \d+ mhz (\d+) (\d+) sent (-?\d+) plug (-?\d+) ends((?: -?\d+)+)$', l)
        if m: rows.append(dict(round=int(m[1]), arm=m[2], size=m[3], n=int(m[4]), mhz=(int(m[5]), int(m[6])), sent=int(m[7]), plug=int(m[8]), ends=[int(x) for x in m[9].split()]))
    return rows

def why_not(r, clock):
    if r['round'] == 0: return 'round 0'
    if r['plug'] < 0 or min(r['ends']) < 0: return 'a fence without a time'
    if r['sent'] + 50 > r['plug']: return 'not all sent behind the plug'
    if min(r['ends']) < r['plug']: return 'a pass ended before the plug'
    if r['mhz'][0] != r['mhz'][1]: return 'the clock changed'
    if r['mhz'][0] != clock: return 'another clock'

q = lambda v, p: sorted(v)[round(p * (len(v) - 1))]
def show(v): return f'{st.median(v):6.0f}  ({q(v, .1):.0f} to {q(v, .9):.0f}; {len(v)})' if len(v) >= NEED else f'  says nothing ({len(v)} rounds)'

def read(text, out=print):
    rows = parse(text); counted = [r for r in rows if r['round']]
    if not counted: out('NOTHING: no rows'); return {}
    clock = collections.Counter(r['mhz'][0] for r in counted if r['mhz'][0] == r['mhz'][1]).most_common(1); clock = clock[0][0] if clock else 0
    left = collections.Counter(); cost = {}; span = {}; alternates = collections.defaultdict(list)
    for r in rows:
        w = why_not(r, clock)
        if w: left[w, r['arm']] += w != 'round 0'; continue
        total = max(r['ends']) - r['plug']; span[r['arm'], r['size'], r['n'], r['round']] = total
        if r['n'] == 6: cost[r['arm'], r['size'], r['round']] = total / 6
        if r['arm'] in 'EH' and r['n'] == 6:
            order = [k % 2 for _, k in sorted((e, k) for k, e in enumerate(r['ends']))]; alternates[r['arm'], r['size']].append(sum(a != b for a, b in zip(order, order[1:])))
    out(f'{len(rows)} rows, {len(span)} count, at {clock} MHz; left out: ' + (', '.join(f'{w} ({a}) {n}' for (w, a), n in sorted(left.items()) if n) or 'none'))
    got = {}; rounds = range(1, 1 + max(r['round'] for r in rows)); sizes = ['8x9', '224x112']
    diff = lambda a, b, s: [cost[a, s, k] - cost[b, s, k] for k in rounds if (a, s, k) in cost and (b, s, k) in cost]
    for s in sizes:
        out(f'-- {s}, us a pass: median (10 to 90 %; rounds)')
        for a in 'ABCDEFGHZ': v = [cost[a, s, k] for k in rounds if (a, s, k) in cost]; out(f'  {a}          {show(v)}'); got[a, s] = st.median(v) if len(v) >= NEED else None
        for a in 'AEFG':
            v = [(span[a, s, 6, k] - span[a, s, 1, k]) / 5 for k in rounds if (a, s, 6, k) in span and (a, s, 1, k) in span]; out(f'  {a} slope    {show(v)}'); got[a + ' slope', s] = st.median(v) if len(v) >= NEED else None
        for a, b, t in (('B', 'A', 'reading the one before'), ('C', 'B', "iDroid's barrier"), ('D', 'A', 'six submits'), ('E', 'D', 'two devices in turn'), ('F', 'B', 'dispatches'), ('G', 'D', 'a fence each'), ('H', 'G', 'two devices, order held'), ('Z', 'G', 'waiting at every stage')):
            v = diff(a, b, s); out(f'  {a} - {b}      {show(v)}  {t}'); got[a + '-' + b, s] = st.median(v) if len(v) >= NEED else None
        for a in 'EH':
            v = alternates[a, s]; out(f'  {a}: changes of device in the order of the ends, of 5: median {st.median(v) if v else "-"}'); got[a + ' turns', s] = st.median(v) if v else None
    g = lambda k: got[k, '8x9']
    out('-- the bars, on 8x9')
    space = g('H-G') if g('H-G') is not None else None; free = g('E-D') if g('E-D') is not None and (g('E turns') or 0) >= 4 else None
    word = lambda x: 'SAYS NOTHING' if x is None else 'MOST OF IT' if x >= 80 else 'NOT IT' if x <= 30 else 'A PART OF IT'
    got['space'] = word(space); out(f'  the change of address space and context (H - G): {got["space"]}; without fences (E - D): {word(free)}')
    a = g('A slope'); got['price'] = 'SAYS NOTHING' if a is None else 'A PASS HAS THAT PRICE FOR HIM TOO' if a >= 130 else 'HIS IS CHEAP: look at our job' if a <= 80 else 'BETWEEN'; out(f'  one address space, one submit, against our 176 (A slope): {got["price"]}')
    f = None if None in (g('F slope'), a) else g('F slope') / a if a > 0 else None; got['kicks'] = 'SAYS NOTHING' if f is None else 'WORTH A DESIGN' if f < .5 else 'NOT WORTH IT' if f > .8 else 'BETWEEN'; out(f'  dispatches in place of passes (F slope over A slope): {got["kicks"]}')
    c = g('C-B'); got['barrier'] = 'SAYS NOTHING' if c is None else 'COSTS HIM' if c >= 30 else 'COSTS NOTHING TO SPEAK OF'; out(f"  iDroid's barrier (C - B): {got['barrier']}")
    return got

def test():
    def log(price, single=None, sent=900, plug=4000, mhz=lambda r, a: (396, 396), order=None):
        t = []
        for r in range(9):
            for s in ('8x9', '224x112'):
                for a in 'ABCDEFGHZ':
                    for n in ((6, 1) if a in 'AEFG' else (6,)):
                        p = price[a] + 7 * r; end = 100 + n * p; k = n if a in 'DEGHZ' else 1
                        e = [plug + 100 + round((i + 1) * p) for i in range(k)] if k > 1 else [plug + round(end)]
                        if order and a == 'E' and k > 1: e = [e[i] for i in order]
                        c = mhz(r, a); t.append(f'row: round {r} arm {a} size {s} n {n} loops 64 mhz {c[0]} {c[1]} sent {sent} plug {plug} ends ' + ' '.join(map(str, e)))
        return '\n'.join(t)
    base = dict(A=150, B=150, C=200, D=150, E=160, F=40, G=170, H=180, Z=170); quiet = lambda *a: None
    r = read(log(base), quiet); assert (r['space'], r['price'], r['kicks'], r['barrier']) == ('NOT IT', 'A PASS HAS THAT PRICE FOR HIM TOO', 'WORTH A DESIGN', 'COSTS HIM'), r
    # A drift over the rounds is in both arms of a difference and goes.
    assert abs(r['C-B', '8x9'] - 50) < 1 and abs(r['A slope', '8x9'] - 150 - 7 * 4.5) < 1
    r = read(log({**base, 'H': 260, 'A': 40, 'F': 38, 'C': 150}), quiet); assert (r['space'], r['price'], r['kicks'], r['barrier']) == ('MOST OF IT', 'HIS IS CHEAP: look at our job', 'NOT WORTH IT', 'COSTS NOTHING TO SPEAK OF'), r
    assert read(log({**base, 'H': 220}), quiet)['space'] == 'A PART OF IT'
    assert read(log(base, sent=3960), quiet)['space'] == 'SAYS NOTHING'
    assert read(log(base, mhz=lambda r, a: (396, 1094) if a == 'G' else (396, 396)), quiet)['space'] == 'SAYS NOTHING'
    assert read(log(base, mhz=lambda r, a: (1094, 1094) if r < 3 else (396, 396)), quiet)['space'] == 'NOT IT'
    said = []; read(log({**base, 'E': 300}, order=[0, 2, 4, 1, 3, 5]), said.append); assert any('(E - D): SAYS NOTHING' in x for x in said)
    said = []; read(log({**base, 'E': 300}), said.append); assert any('(E - D): MOST OF IT' in x for x in said)
    assert read('', quiet) == {}; print('read.py: the tests pass')

if __name__ == '__main__': test() if sys.argv[1:] == ['--test'] else read(open(sys.argv[1], errors='replace').read())
