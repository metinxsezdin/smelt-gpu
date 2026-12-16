"""Step 3: what register 0 holds when a group reads it. Model: group n sees the value written by group n-2
(group 2 sees group 1). Checked by predicting the wrong results of plain chains, and by writing every
operation after the first twice, which must then give the right result."""
import sys; from asm import *; from test_asm2 import chain, C
def stale(steps):
    """Result of the plain chain under the model."""
    def f(r):
        out = []
        for n, s in enumerate(steps):
            t = 0 if n == 0 else out[0] if n == 1 else out[n - 2]
            R = [t] + list(r); a, b = R[s[1]], R[s[2]]
            out.append({"shl": a << (b & 31), "and": a & b, "mul": a * b, "sub": a - b if s[-1] == 2 else b - a}[s[0]] & M)
        return out[-1]
    return f
dup = lambda s: s[:1] + [x for q in s[1:] for x in (q, q)]
if __name__ == "__main__":
    P = [(n + "_plain_model", "shl_3_4", chain(s)[0], stale(s)) for n, s in C.items()]
    fits = lambda s: sum(len(op(*q)) for q in s) <= 256 - 36 - len(code("and_0_1").rstrip(b"\0")[40:])
    Q = [(n + "_doubled", "shl_3_4", chain(dup(s))[0], chain(s)[1]) for n, s in C.items() if fits(dup(s))]
    print("too long when doubled:", [n for n, s in C.items() if not fits(dup(s))])
    for k in range(int((sys.argv[2:] or [3])[0])): print("--- run", k + 1); run(P + Q, sys.argv[1])
