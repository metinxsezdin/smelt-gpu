"""Writes NAME.bin (256 bytes of code) and NAME.txt (1024 expected words) for rawcompute --submit MASK CODE EXPECT.
usage: mkraw.py DIR. Programs: same length as the vendor's, shorter, shortest, and longer dependent chains (bit 45)."""
import os, sys; import asm, test_dep; from asm import *
test_dep.EXTRA = (45,)
P = {"same_sub_5_2": ([op("sub", 6, 3, 2)], lambda r: r[5] - r[2]), "short_shl_5_2": ([op("shl", 6, 3)], lambda r: r[5] << (r[2] & 31)),
     "short_and4": ([bytes.fromhex("78100282")], lambda r: r[0] & r[1]),
     "chain5": test_dep.chain([("sub", 4, 2), ("mul", 6, None), ("sub", 3, 1), ("mul", 2, None), ("sub", 7, 2)]),
     "chain3": test_dep.chain([("mul", 5, None), ("sub", 7, 1), ("mul", 3, None)])}
def expect(f):
    e = V[:]
    for b in range(32):
        r = [V[32 * k + b] for k in range(8)]; e[256 + b] = f(r) & M
        for k in range(8): e[288 + 32 * k + b] = r[k] * (0x1001 + 34 * k) & M
    return e
if __name__ == "__main__":
    os.makedirs(sys.argv[1], exist_ok=True)
    for n, (g, f) in P.items():
        c = build("sub_3_4", g); open(f"{sys.argv[1]}/{n}.bin", "wb").write(c); open(f"{sys.argv[1]}/{n}.txt", "w").write("\n".join(f"{x:08x}" for x in expect(f)))
        print(n, len(c.rstrip(b"\0")), "bytes", b"".join(g).hex())
