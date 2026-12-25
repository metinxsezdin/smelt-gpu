#!/usr/bin/env python3
"""read2.py LOG: the rows of `vkrows --second` by the bars of README2.txt, frozen before the run. read2.py --test
END TO END: (the last end - the first end) / 5, as `sizes` measured rows of our jobs, for all arms. BEHIND THE PLUG, (the row's end - the plug's end) / 6, as read.py has it, for the arms with a plug.
A row counts if every fence has its time, the clock stood, and all of it was sent 50 us before the GPU could be through with what came first: the plug, or without one the first pass. Differences are taken
within a round."""
import re, sys, collections, statistics as st
NEED = 5
OURS = 176  # `sizes`: 8x9 of ours, three colours, from an idle GPU, end to end, 396 MHz
DEAR, SAME = OURS / 1.5, OURS / 1.25  # his figure for the same start: up to 117 ours is dearer, from 141 on it is not
q = lambda v, p: sorted(v)[round(p * (len(v) - 1))]
show = lambda v: f'{st.median(v):6.0f}  ({q(v, .1):.0f} to {q(v, .9):.0f}; {len(v)})' if len(v) >= NEED else f'  says nothing ({len(v)} rounds)'

def read(text, out=print):
    rows = [dict(round=int(m[1]), arm=m[2], size=m[3], mhz=(m[4], m[5]), sent=int(m[6]), plug=int(m[7]), ends=[int(x) for x in m[8].split()])
            for m in re.finditer(r'^row: round (\d+) arm (\w) size (\S+) n 6 loops \d+ mhz (\d+) (\d+) sent (-?\d+) plug (-?\d+) ends((?: -?\d+)+)$', text, re.M)]
    same = collections.Counter(r['mhz'][0] for r in rows if r['round'] and r['mhz'][0] == r['mhz'][1]).most_common(1); clock = same[0][0] if same else None
    behind, across, left = {}, {}, collections.Counter()
    for r in rows:
        if not r['round']: continue
        bare = r['arm'].islower(); why = 'a fence without a time' if min(r['ends']) < 0 or r['plug'] < 0 else 'the clock' if r['mhz'] != (clock, clock) else None
        if not why: why = 'not all sent in time' if r['sent'] + 50 > (min(r['ends']) if bare else r['plug']) else 'a pass ended before the plug' if not bare and min(r['ends']) < r['plug'] else None
        if why: left[why, r['arm']] += 1; continue
        k = r['arm'], r['size'], r['round']; across[k] = (max(r['ends']) - min(r['ends'])) / 5
        if not bare: behind[k] = (max(r['ends']) - r['plug']) / 6
    out(f'{len(rows)} rows of six, {len(across)} count, at {clock} MHz; left out: ' + (', '.join(f'{w} ({a}) {n}' for (w, a), n in sorted(left.items())) or 'none')); got = {}
    of = lambda t, a, s: [v for (x, y, _), v in sorted(t.items()) if (x, y) == (a, s)]
    diff = lambda t, a, b, s: [t[a, s, k] - t[b, s, k] for k in range(1, 100) if (a, s, k) in t and (b, s, k) in t]
    med = lambda v: st.median(v) if len(v) >= NEED else None
    for s in ('8x9', '224x112'):
        out(f'-- {s}, us a pass: median (10 to 90 %; rounds)')
        for a in 'DSsTtLl':
            if s != '8x9' and a in 'Ll': continue
            v = of(across, a, s); got[a, s] = med(v); out(f'  {a}  end to end {show(v)}' + (f'     behind the plug {show(of(behind, a, s))}' if a.isupper() else ''))
        for a, b, t, w in (('S', 'D', behind, 'two submits for six, behind the plug'), ('s', 'S', across, 'from an idle GPU, end to end'), ('t', 'T', across, 'from an idle GPU, end to end'), ('T', 'S', behind, 'three colours, behind the plug'), ('L', 'S', behind, 'a target of 780x1740, behind the plug')):
            if s != '8x9' and a == 'L': continue
            v = diff(t, a, b, s); got[a + '-' + b, s] = med(v); out(f'  {a} - {b}   {show(v)}  {w}')
    d, t = got['s', '8x9'], got['T-S', '8x9']; out('-- the bars, on 8x9')
    says = lambda x: 'SAYS NOTHING' if x is None else 'WE ARE DEARER' if x <= DEAR else 'WITHDRAWN: his costs as much' if x >= SAME else 'NOT DECIDED'
    was = got['D', '8x9']; steady = was is not None and 50 <= was <= 100; mhz = clock == '396'
    got['one'] = says(d); got['dearer'] = says(got['t', '8x9']) if steady and mhz else 'SAYS NOTHING'
    got['three'] = 'SAYS NOTHING' if t is None else 'COST HIM' if t >= 40 else 'NOT IT' if t <= 15 else 'A PART'
    out(f"  the same start as our {OURS}, an idle GPU, and three colours as ours (t): {got['dearer']}" + ('' if steady and mhz else f' (D is {was}, not 50 to 100 as in vkrows, or the clock is {clock}, not 396)'))
    out(f"  the same with one colour (s): {got['one']}"); out(f"  iOS's three colours (T - S): {got['three']}"); return got

def test():
    def log(**p):
        t = []
        for r in range(9):
            for a in 'DSsTtLl':
                for s in ('8x9', '224x112'):
                    if a in 'Ll' and s != '8x9': continue
                    x = p[a] + 3 * r; first = 3000 + 100 if a.isupper() else 900; ends = range(6) if a == 'D' else (0, 5)
                    t.append(f'row: round {r} arm {a} size {s} n 6 loops 64 mhz 396 396 sent {p.get("sent", 700)} plug {3000 if a.isupper() else 0} ends ' + ' '.join(str(first + i * x) for i in ends))
        return '\n'.join(t)
    no = lambda *a: None; base = dict(D=60, S=60, s=65, T=62, t=70, L=280, l=290); of = lambda **p: read(log(**{**base, **p}), no)
    r = of(); assert r['dearer'] == r['one'] == 'WE ARE DEARER' and r['three'] == 'NOT IT' and abs(r['s', '8x9'] - 78.5) < 1, r
    r = of(s=100, t=150, T=120); assert r['dearer'].startswith('WITHDRAWN') and r['one'] == 'WE ARE DEARER' and r['three'] == 'COST HIM', r
    assert of(t=115)['dearer'] == 'NOT DECIDED'
    assert of(D=160)['dearer'] == 'SAYS NOTHING'  # not the figure vkrows had
    assert read(log(**base).replace('396 396', '1094 1094'), no)['dearer'] == 'SAYS NOTHING'
    r = of(sent=880); assert r['dearer'] == r['one'] == 'SAYS NOTHING' and r['three'] == 'NOT IT', r  # the CPU too late behind the first pass, in time behind the plug
    assert of(sent=2990)['three'] == 'SAYS NOTHING'
    assert read('', no)['dearer'] == 'SAYS NOTHING'; print('read2.py: the tests pass')

if __name__ == '__main__': test() if sys.argv[1:] == ['--test'] else read(open(sys.argv[1], errors='replace').read())
