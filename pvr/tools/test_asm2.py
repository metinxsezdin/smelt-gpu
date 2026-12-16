"""Step 2: operation chains written by us. Register 0 is t (every operation writes it), registers 1-8 are r0-r7.
Also: the program must not be shorter than the original one (the short_* tests are expected to fail)."""
import random, sys; from asm import *
def chain(steps):
    """steps: (op, a, b[, neg]) with register numbers. Returns the groups and a function computing t."""
    def f(r):
        R = [0] + list(r)
        for s in steps:
            n, a, b = s[0], R[s[1]], R[s[2]]
            R[0] = {"shl": a << (b & 31), "and": a & b, "mul": a * b, "sub": a - b if s[-1] == 2 else b - a}[n] & M
        return R[0]
    return [op(*s) for s in steps], f
C = {"chain4": [("sub", 4, 5, 2), ("mul", 0, 6), ("and", 0, 3), ("shl", 0, 2)], "chain3": [("shl", 8, 1), ("sub", 3, 0, 2), ("mul", 7, 0)]}
rnd = random.Random(1)
for k in range(12):
    s = [(rnd.choice(("sub", "mul")), rnd.randint(1, 7), rnd.randint(1, 8))]
    for _ in range(rnd.randint(2, 6)):
        n = rnd.choice(("sub", "mul", "and", "shl")); x = rnd.randint(1, 7); s.append((n, 0, x) if rnd.random() < .5 else (n, x, 0))
    C[f"rand{k}"] = [q + (rnd.choice((1, 2)),) if q[0] == "sub" else q for q in s]
T = [(n, "shl_3_4", *chain(s)) for n, s in C.items()]
a4 = bytes.fromhex("78100282"); e4 = lambda r: r[0] & r[1]
T += [("and4_in_and4", "and_0_1", [a4], e4), ("short_and4_in_and8", "and_3_4", [a4], e4), ("short_and4_in_shl", "shl_3_4", [a4], e4), ("short_and4_in_sub", "sub_3_4", [a4], e4), ("short_none_in_and4", "and_0_1", [], None)]
if __name__ == "__main__":
    for n, s in C.items(): print(n, s)
    for k in range(3): print("--- run", k + 1); run(T, sys.argv[1])
