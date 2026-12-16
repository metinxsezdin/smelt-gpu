"""A = sub r3-r4 written to destination bits 4,9,43 (register D); B = sub with second field 0 plus a subset S of the
bank bits seen in vendor code, first field r2, into t. Prints the subsets S for which t = (r3-r4) - r2."""
import sys, itertools; from asm import *; from test_dst1 import setb
def clr(g, bits):
    v = int.from_bytes(g, "little")
    for k in bits: v &= ~(1 << k)
    return v.to_bytes(len(g), "little")
A = setb(op("sub", 4, 5, 2), (4, 9, 43))
if __name__ == "__main__":
    C = [int(x) for x in (sys.argv[2] if sys.argv[2:] else "7,18,24,29,40,45").split(",")]
    T = [("S" + "_".join(map(str, s)), "shl_3_4", [A, setb(op("sub", 3, 0, 1), s)], lambda r: r[3] - r[4] - r[2]) for n in range(len(C) + 1) for s in itertools.combinations(C, n)]
    run(T, sys.argv[1])
