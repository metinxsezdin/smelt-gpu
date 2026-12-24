#!/usr/bin/env python3
"""rowthreads.py ROWS KEPT: the rows of Settings on one thread, and with 1, 2 and 3 makers beside a thread that kicks, as SHARED-TARGETS.md section 10 says: costs, passes and rows are rows.py's."""
import sys, os, io, contextlib, heapq
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'rows.py')).read()
with contextlib.redirect_stdout(io.StringIO()): exec(compile(src, 'rows.py', 'exec'))
KICK, ASK, FIRST, WAKE = 35, 450 + 100, 550, 50
def made(n):
    make, write = next(c[1:3] for c in COST if P[n]['draws'] <= c[0])
    return make / 10 + 60 + 40 + 36 if K.get(n, (0, 0, 0))[2] else make + write + 40
def row(r, threads, lead, stick=False, scale=1.0):
    """when the last kick is out, counted from Vulkan's signal. stick: passes one kept shape has stay on one thread (templates are not doubled): here all kept ones, the worst case"""
    c = [made(n) * scale for n in r]; free = [-lead + (WAKE if t else 0) for t in range(threads)]; done = [0] * len(r); order = sorted(range(len(r)), key=lambda i: -c[i])
    if stick:
        for i in order:
            t = 0 if K.get(r[i], (0, 0, 0))[2] and threads > 1 else min(range(threads), key=lambda t: free[t]) if threads == 1 else min(range(1, threads), key=lambda t: free[t])
            free[t] += c[i]; done[i] = free[t]
    else:
        heapq.heapify(free)
        for i in order: t = heapq.heappop(free) + c[i]; done[i] = t; heapq.heappush(free, t)
    now = ASK
    for k in range(len(r)): now = max(now, done[k]) + (FIRST if k == 0 else 0) + KICK
    return now
def alone(r, lead):
    """everything on one thread: it makes until the signal comes, then asks, makes what is left and kicks each pass as it is made"""
    return max(0, sum(map(made, r)) - lead) + ASK + FIRST + KICK * len(r)
def two(r, lead):
    """two threads in all: one patches the kept ones, asks and kicks; the other makes what no kept shape has, the largest first"""
    kept = [bool(K.get(n, (0, 0, 0))[2]) for n in r]; b = -lead + WAKE; done = {}
    for i in sorted((i for i in range(len(r)) if not kept[i]), key=lambda i: -made(r[i])): b += made(r[i]); done[i] = b
    t = max(0, sum(made(n) for n, k in zip(r, kept) if k) - lead) + ASK
    for i in range(len(r)): t = max(t, done.get(i, t)) + (FIRST if i == 0 else 0) + KICK
    return t
q = lambda v, p: sorted(v)[min(len(v) - 1, int(p * len(v)))]
rows_ = [r for r, _ in R]
print(len(rows_), 'rows; the making alone, one thread: median %.1f ms; the largest pass of a row: median %.1f, 90 %% %.1f' % (q([sum(map(made, r)) for r in rows_], .5) / 1000, q([max(map(made, r)) for r in rows_], .5) / 1000, q([max(map(made, r)) for r in rows_], .9) / 1000))
anew = [r for r in rows_ if max(map(made, r)) > 2000]; print('rows with a large pass that no kept shape has: %d of %d' % (len(anew), len(rows_)))
for what, rr in (('all rows', rows_), ('rows with such a pass', anew)):
    for lead in (0, 1958):
        v = [alone(r, lead) for r in rr]; print('%-22s %-20s all on one thread: median %.1f, 90 %% %.1f, most %.1f ms' % (what, 'begun at the commit' if lead else 'begun at the signal', q(v, .5) / 1000, q(v, .9) / 1000, max(v) / 1000))
        v = [two(r, lead) for r in rr]; print('%-22s %-20s two threads, kept and kicks | the rest: median %.1f, 90 %% %.1f, most %.1f ms' % (what, 'begun at the commit' if lead else 'begun at the signal', q(v, .5) / 1000, q(v, .9) / 1000, max(v) / 1000))
        for n in (1, 2, 3):
            v = [row(r, n, lead) for r in rr]; w = [row(r, n, lead, True) for r in rr]
            print('%-22s %-20s %d maker%s and one that kicks: median %.1f, 90 %% %.1f, most %.1f ms%s' % (what, 'begun at the commit' if lead else 'begun at the signal', n, ' ' if n == 1 else 's', q(v, .5) / 1000, q(v, .9) / 1000, max(v) / 1000, '' if n == 1 else '; kept ones on one thread alone: %.1f, %.1f' % (q(w, .5) / 1000, q(w, .9) / 1000)))
print('how much lead the making needs so that nothing but ask and kicks is left, one thread: median %.1f ms, 90 %% %.1f' % (q([sum(map(made, r)) - ASK for r in rows_], .5) / 1000, q([sum(map(made, r)) - ASK for r in rows_], .9) / 1000))
# The work, whenever it begins: what a thread has to do for a picture must fit into 8.3 ms, or it falls behind. A picture of Settings has 21.6 passes (step3k), so 21.6 / 11.4 such rows.
ROWS = 21.6 / (sum(map(len, rows_)) / len(rows_)); kept = lambda n: bool(K.get(n, (0, 0, 0))[2]); mean = lambda v: sum(v) / len(v)
A = [sum(made(n) for n in r if kept(n)) + ASK + FIRST + KICK * len(r) for r in rows_]; Z = [sum(made(n) for n in r if not kept(n)) for r in rows_]
print('work for a picture of %.1f rows, mean: one thread %.1f ms; of two, the one with the kept passes and the kicks %.1f, the other %.1f. If every row has a large pass that no kept shape has: %.1f; %.1f and %.1f'
    % (ROWS, ROWS * mean([a + z for a, z in zip(A, Z)]) / 1000, ROWS * mean(A) / 1000, ROWS * mean(Z) / 1000, *(ROWS * mean(v) / 1000 for v in ([a + z for a, z, r in zip(A, Z, rows_) if r in anew], [a for a, r in zip(A, rows_) if r in anew], [z for z, r in zip(Z, rows_) if r in anew]))))
# No count may be better with fewer threads.
assert all(row(r, 3, l) <= row(r, 2, l) + WAKE <= row(r, 1, l) + 2 * WAKE and row(r, 1, l) <= alone(r, l) and row(r, 2, l) <= two(r, l) + 2 * WAKE and two(r, l) <= alone(r, l) + WAKE for r in rows_ for l in (0, 1958)), 'the counts contradict each other'
