"""Destination field search, step 2: sub r3-r4 with destination bits D, then and(X,X) into t (optionally after a padding and).
Prints for which D and X t equals r3-r4."""
import sys; from asm import *; from test_dst1 import setb
e = lambda r: r[3] - r[4]
if __name__ == "__main__":
    Ds = [[int(x) for x in s.split("+")] for s in sys.argv[2].split(",")]; Xs = range(1, 16); pad = sys.argv[3:] == ["pad"]
    T = [(f"D{'+'.join(map(str, D))}_X{x}", "shl_3_4", [setb(op("sub", 4, 5, 2), D)] + ([op("and", 2, 2)] if pad else []) + [op("and", x, x)], e) for D in Ds for x in Xs]
    run(T, sys.argv[1])
