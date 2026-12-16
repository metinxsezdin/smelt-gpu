"""Destination field search: one sub (r3-r4) with extra bits set; prints where its result appears (t or a stored r_k slot)."""
import sys, itertools; from asm import *
def setb(g, bits):
    v = int.from_bytes(g, "little")
    for k in bits: v |= 1 << k
    return v.to_bytes(len(g), "little")
def where(w):
    r = lambda b: [V[32 * k + b] for k in range(8)]
    e = lambda b: (r(b)[3] - r(b)[4]) & M
    out = []
    if all(w[256 + b] == e(b) for b in range(32)): out.append("t")
    for k in range(8):
        if all(w[288 + 32 * k + b] == e(b) * (0x1001 + 34 * k) & M for b in range(32)): out.append(f"r{k}")
        elif not all(w[288 + 32 * k + b] == V[32 * k + b] * (0x1001 + 34 * k) & M for b in range(32)): out.append(f"r{k}?")
    return out
if __name__ == "__main__":
    B = [int(x) for x in sys.argv[2].split(",")] if sys.argv[2:] else [4, 9, 43, 45]
    T = [("d_" + "_".join(map(str, s)) or "d_none", "shl_3_4", [setb(op("sub", 4, 5, 2), s)], None) for n in range(len(B) + 1) for s in itertools.combinations(B, n)]
    T[0] = ("d_none",) + T[0][1:]
    W = run(T, sys.argv[1])
    for n, w in W.items(): print(n, where(w))
