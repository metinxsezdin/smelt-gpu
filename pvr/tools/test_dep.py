"""Dependent operations through register D: destination bits 4,9,43 write D instead of t; second-field value 0 plus
bits 7 and 24 reads D (sub and mul). Plain chains (no doubling): every operation but the last writes D, the last t.
test_dep.py DIR [runs] [extra bits set in every group, e.g. 45]"""
import random, sys; from asm import *; from test_dst1 import setb
DST, RD = (4, 9, 43), (7, 24)
def g(name, a, readD, toD, neg=None):
    x = op(name, a, 0 if readD else 1, neg)
    return setb(x, (RD if readD else ()) + (DST if toD else ()) + EXTRA)
EXTRA = ()
def chain(steps):
    """steps: (op, register a (first field), neg). The first step reads a and register 1 (r0), the others a and D."""
    G = []
    for n, (name, a, neg) in enumerate(steps): G.append(g(name, a, n > 0, n < len(steps) - 1, neg))
    def f(r):
        R = [0] + list(r); d = None
        for n, (name, a, neg) in enumerate(steps):
            x, y = R[a], (d if n else R[1])
            d = {"mul": x * y, "sub": x - y if neg == 2 else y - x}[name] & M
        return d
    return G, f
rnd = random.Random(5); C = {}
for k in range(14):
    C[f"c{k}"] = [(o, rnd.randint(1, 7), rnd.choice((1, 2)) if o == "sub" else None) for o in (rnd.choice(("sub", "mul")) for _ in range(rnd.randint(3, 8)))]
if __name__ == "__main__":
    if sys.argv[3:]: EXTRA = tuple(int(x) for x in sys.argv[3].split(","))
    T = [(n, "shl_3_4", *chain(s)) for n, s in C.items()]
    for k in range(int((sys.argv[2:] or [1])[0])): print("--- run", k + 1); run(T, sys.argv[1])
