"""Batch 3: which code bits select the two source registers of an operation.
Usage: python3 ana3.py [OUTDIR]   (default: PVR_DIR/out3, as pulled from the phone)
Shaders are named OP_I_J: r0..r7 are live and the operation reads rI and rJ."""
import collections, glob, os, struct, sys
from paths import D
out = sys.argv[1] if len(sys.argv) > 1 else D + "out3"
PRE, N, NEAR = bytes.fromhex("f04200500d"), 1200, 16   # program start, bytes kept, max differing bytes

P = {}
for p in glob.glob(os.path.join(out, "*.bin")):
    b = open(p, "rb").read(); q = 0; h = None
    while q + 16 <= len(b) and h is None:
        a, s = struct.unpack_from("<QQ", b, q); m = b[q + 16:q + 16 + s]; q += 16 + s; i = m.find(PRE)
        if i >= 0: h = m[i:i + N].ljust(N, b"\0")
    P[os.path.basename(p)[:-4]] = h
got = {n: v for n, v in P.items() if v}
print("captured", len(got), "of", len(P), "| missing:", sorted(n for n, v in P.items() if not v)[:10])
r = os.path.join(out, "results.txt")
if os.path.exists(r): print("FAIL lines:", [l.strip() for l in open(r) if "FAIL" in l][:10] or "none")
open(D + "isa_codes3.txt", "w").write("\n".join(f"{n} {v.hex()}" for n, v in sorted(got.items())))

bd = lambda x, y: sum(a != b for a, b in zip(x, y))
bit = lambda v, k: v[k >> 3] >> (k & 7) & 1
for op in sorted({n.split("_")[0] for n in got}):
    S = {tuple(map(int, n.split("_")[1:])): v for n, v in got.items() if n.split("_")[0] == op}
    ref = min(S, key=lambda k: sorted(bd(S[k], v) for v in S.values())[len(S) // 2])   # most typical program
    K = {k: v for k, v in S.items() if bd(S[ref], v) <= NEAR}
    print(f"\n== {op}: {len(S)} programs, reference {ref}, {len(K)} within {NEAR} bytes of it; distance histogram:",
          sorted(collections.Counter(bd(S[ref], v) for v in S.values()).items()))
    G = collections.defaultdict(list)
    for k in range(N * 8):
        if len({bit(v, k) for v in K.values()}) < 2: continue
        fi = all(len({bit(v, k) for (i, j), v in K.items() if i == x}) <= 1 for x in range(8))
        fj = all(len({bit(v, k) for (i, j), v in K.items() if j == x}) <= 1 for x in range(8))
        G["I" if fi and not fj else "J" if fj and not fi else "both" if fi else "mixed"].append(k)
    for c, src in (("I", 0), ("J", 1)):
        print(f" bits that depend only on {c} (bit = byte*8+bit): {G[c]}")
        for x in range(8):
            v = next((v for k, v in K.items() if k[src] == x), None)
            print(f"   r{x}: " + ("".join(str(bit(v, k)) for k in G[c]) if v else "not seen"))
    print(" depend on I and J together:", G["mixed"][:64], "..." if len(G["mixed"]) > 64 else "")
    if G["both"]: print(" too few samples to tell:", G["both"][:64])
    print(" programs left out (other layout):", sorted(k for k in S if k not in K))
