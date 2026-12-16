"""Batch 3: which code bits select the two source registers of an operation.
Usage: python3 ana3.py [OUTDIR]   (default: PVR_DIR/out3, as pulled from the phone)
Shaders are named OP_I_J: r0..r7 are live and the operation reads rI and rJ.
The program is at 0x3280 of a 16 KiB mapping. (The bytes f04200500d that ana2.py looks for also start constant
driver programs, and batch 3 programs do not start with them.) Every program is the same body, eight 12-byte
multiply groups, with the tested operation inserted between two groups; the insertion is what gets compared."""
import collections, glob, gzip, os, struct, sys
from paths import D
out = sys.argv[1] if len(sys.argv) > 1 else D + "out3"
PRE, OFF, N, HEAD, GRP = bytes.fromhex("5b46830e02080080"), 0x3280, 0x100, 0x24, 12

P = {}
for p in glob.glob(os.path.join(out, "*.bin")):
    b = open(p, "rb").read(); q = 0; h = None
    while q + 16 <= len(b):
        a, s = struct.unpack_from("<QQ", b, q); m = b[q + 16:q + 16 + s]; q += 16 + s
        if s == 16384 and m[OFF:OFF + len(PRE)] == PRE: h = m[OFF:OFF + N]
    P[os.path.basename(p)[:-4]] = h
got = {n: v for n, v in P.items() if v}
print("captured", len(got), "of", len(P), "| missing:", sorted(n for n, v in P.items() if not v)[:10])
r = os.path.join(out, "results.txt")
if os.path.exists(r): print("FAIL lines:", [l.strip() for l in open(r) if "FAIL" in l][:10] or "none")
gzip.open(D + "isa_codes3.txt.gz", "wt").write("\n".join(f"{n} {v.hex()}" for n, v in sorted(got.items())) + "\n")

# body = and_0_1 without its 4 inserted bytes; check() below proves it against every program
body = got["and_0_1"][:HEAD] + got["and_0_1"][HEAD + 4:]; body = body.rstrip(b"\0")
def insertion(v):
    v = v.rstrip(b"\0"); L = len(v) - len(body)
    for k in range(HEAD, HEAD + 8 * GRP + 1, GRP):
        if L > 0 and v[:k] == body[:k] and v[k + L:] == body[k:]: return (k - HEAD) // GRP, v[k:k + L]
X = {n: insertion(v) for n, v in got.items()}
print("body + one insertion:", sum(x is not None for x in X.values()), "of", len(X), "| others:", sorted(n for n, x in X.items() if not x))

bit = lambda v, k: v[k >> 3] >> (k & 7) & 1
for op in sorted({n.split("_")[0] for n in got}):
    A = {tuple(map(int, n.split("_")[1:])): x for n, x in X.items() if x and n.split("_")[0] == op}
    if op in ("and", "mul"):
        print(f"\n{op}: same code for (i,j) and (j,i):", all(A.get((j, i)) == x for (i, j), x in A.items()))
    for L in sorted({len(x[1]) for x in A.values()}):
        K = {k: x[1] for k, x in A.items() if len(x[1]) == L}
        if op in ("and", "mul"): K = {k: v for k, v in K.items() if k[0] < k[1]}
        print(f"\n== {op}, {L} bytes: {len(K)} programs")
        for k, v in sorted(K.items()): print("  ", k, "after group", A[k][0], v.hex())
        for k in range(L * 8):
            if len({bit(v, k) for v in K.values()}) < 2: continue
            t = [[{bit(v, k) for p, v in K.items() if p[s] == x} for x in range(8)] for s in (0, 1)]
            dep = [n for n, c in zip("IJ", t) if all(len(s) <= 1 for s in c)]
            show = lambda c: "".join(str(*s) if len(s) == 1 else "-" for s in c)
            print(f"   bit {k:3}:", " ".join(f"{n} r0..r7={show(t['IJ'.index(n)])}" for n in dep) or "I and J together")

# Decoded fields, bits listed from least significant; the register number is i+1 for ri. Each op is predicted from ONE program.
F = {"shl": ((25, 36, 44, 47), (13, 17, 34, 29)), "and": ((25, 36, 44, 47), (13, 17, 34, 29)),
     "mul": ((42, 61, 57), (6, 16, 17, 36)), "sub": ((15, 38, 37), (6, 16, 17, 36))}
def put(v, bits, n):
    for s, k in enumerate(bits): v = v & ~(1 << k) | (n >> s & 1) << k
    return v
print("\nPrediction from one program per operation (and: 8-byte form only):")
for op, (fa, fb) in F.items():
    K = {tuple(map(int, n.split("_")[1:])): x[1] for n, x in X.items() if x and n.startswith(op) and not (op == "and" and len(x[1]) == 4)}
    seed = (3, 4); good = 0; bad = []
    for (i, j), v in sorted(K.items()):
        a, b = (i, j) if op == "shl" else (min(i, j), max(i, j))   # others: lower register always in the first field
        t = put(put(int.from_bytes(K[seed], "little"), fa, a + 1), fb, b + 1)
        if op == "sub": t = put(t, (84, 85), 2 if i < j else 1)     # which field is negated
        if t == int.from_bytes(v, "little"): good += 1
        else: bad.append((i, j))
    print(f"   {op}: {good} of {len(K)} exact (seed {seed} included)", "wrong:" if bad else "", bad or "")
