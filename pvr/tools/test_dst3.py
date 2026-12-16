"""Runs vendor groups (hex, ',' between groups) in our shader and explains t as a sub/mul/and of r0..r7 and one earlier result."""
import sys, itertools; from asm import *
def explain(w):
    R = lambda b: [V[32 * k + b] for k in range(8)]
    c = {f"r{i}": (lambda b, i=i: R(b)[i]) for i in range(8)}
    c.update({f"(r{i}-r{j})": (lambda b, i=i, j=j: R(b)[i] - R(b)[j] & M) for i in range(8) for j in range(8) if i != j})
    hits = [f"{x}-{y}" for (x, f), (y, g) in itertools.product(c.items(), repeat=2) if all(w[256 + b] == f(b) - g(b) & M for b in range(32))]
    hits += [f"{x}" for x, f in c.items() if all(w[256 + b] == f(b) for b in range(32))]
    for co in itertools.product((-1, 0, 1), repeat=8):
        if all(w[256 + b] == sum(k * x for k, x in zip(co, R(b))) & M for b in range(32)): hits.append("lin" + str(co))
    return hits or ["none"]
if __name__ == "__main__":
    T = [(f"v{n}", "shl_3_4", [bytes.fromhex(g.replace(" ", "")) for g in a.split(",")], None) for n, a in enumerate(sys.argv[2:])]
    W = run(T, sys.argv[1]); import json; json.dump(W, open(sys.argv[1] + "/W.json", "w"))
    for (n, _, g, _), a in zip(T, sys.argv[2:]):
        if n in W: print(n, a, explain(W[n])[:6])
