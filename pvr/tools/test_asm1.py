"""Step 1: unchanged code, then register pairs the compiler did not choose for this shader, then orders it never produces."""
import sys; from asm import *
T = [("base_sub34", "sub_3_4", [op("sub", 4, 5, 2)], lambda r: r[3] - r[4])]
T += [(f"sub_{i}_{j}", "sub_3_4", [op("sub", i + 1, j + 1, 2)], lambda r, i=i, j=j: r[i] - r[j]) for i, j in ((0, 7), (6, 1), (5, 2), (2, 2))]
T += [("shl_5_2", "sub_3_4", [op("shl", 6, 3)], lambda r: r[5] << (r[2] & 31)), ("and_6_1", "sub_3_4", [op("and", 7, 2)], lambda r: r[6] & r[1]), ("mul_6_1", "sub_3_4", [op("mul", 7, 2)], lambda r: r[6] * r[1])]
if __name__ == "__main__": run(T[:1] if sys.argv[2:] else T, sys.argv[1])
