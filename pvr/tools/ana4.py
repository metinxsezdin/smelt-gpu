"""Group length and end of program. Usage: python3 ana4.py [OUTDIR]  (dumps of batch 3, default PVR_DIR/out3)
Rule tested: code is 32-bit little-endian words, and bit 31 set marks the last word of a group."""
import collections, glob, os, struct, sys
from paths import D
out = sys.argv[1] if len(sys.argv) > 1 else D + "out3"
START = (bytes.fromhex("f0420050"), bytes.fromhex("5b46830e"))

def groups(code, bit=31):
    g, c = [], []
    for (x,) in struct.iter_unpack("<I", code):
        c.append(x)
        if x >> bit & 1: g.append(tuple(c)); c = []
    return g, c
hexg = lambda g: " ".join(struct.pack("<I", x).hex() for x in g)

def programs(path):
    """Blocks starting at a multiple of 128 with a known start, up to the first 16 zero bytes."""
    b = open(path, "rb").read(); q = 0
    while q + 16 <= len(b):
        a, s = struct.unpack_from("<QQ", b, q); m = b[q + 16:q + 16 + s]; q += 16 + s
        for o in range(0, len(m), 128):
            if m[o:o + 4] in START:
                e = o
                while e < len(m) and any(m[e:e + 16]): e += 4
                yield s, o, m[o:e]

if __name__ == "__main__":
    seen = {}
    for p in glob.glob(os.path.join(out, "*.bin")):
        for s, o, c in programs(p): seen.setdefault(c, (s, o))
    print("distinct code blocks:", len(seen))
    for bit in (31, 30, 26, 18, 15, 7):
        L = collections.Counter(); rest = 0
        for c in seen:
            g, r = groups(c, bit); rest += bool(r); L.update(map(len, g))
        print(f" stop bit {bit:2}: blocks ending inside a group {rest:3}, group lengths in words {dict(sorted(L.items()))}")
    print("last group of a block:", collections.Counter(hexg(groups(c)[0][-1]) for c in seen))
    nxt = collections.Counter()
    for c in seen:
        g = groups(c)[0]
        for k, x in enumerate(g):
            if x[0] & 0xff == 0x1c: nxt[hexg(x), hexg(g[k + 1]) if k + 1 < len(g) else "END"] += 1
    print("what follows a 1c group:"); [print("  ", k, n) for k, n in nxt.most_common()]
    print("blocks not from our shaders:")
    for c, (s, o) in sorted(seen.items(), key=lambda t: t[1]):
        if c[:4] == START[0] : print("  mapping", s, hex(o), "bytes", len(c), "|", hexg(groups(c)[0][-1]))

    # 1c groups as branches: signed word offset in the first word from bit S up to bit 30; does the target start a group?
    J = []
    for c in sorted(seen, key=lambda c: seen[c]):
        g = groups(c)[0]; pos = [0]
        for x in g: pos.append(pos[-1] + len(x))
        J += [(seen[c][1], pos[k], x, pos) for k, x in enumerate(g) if x[0] & 0xff == 0x1c and x[0] >> 14 & 0x1ffff]
    J = list({(o, p): (o, p, x, pos) for o, p, x, pos in J}.values())
    print("1c groups with a non-zero value in bits 14-30:", len(J))
    def target(p, x, S, base):
        n = x[0] >> S & (1 << 31 - S) - 1
        if n >> 30 - S: n -= 1 << 31 - S
        return p + n + {"start": 0, "word1": 1, "end": len(x)}[base]
    for S in range(11, 18):
        for base in ("start", "word1", "end"):
            T = [(target(p, x, S, base), pos) for o, p, x, pos in J]
            print(f"  offset from bit {S}, relative to {base:5}: on a group {sum(t in pos for t, pos in T)}, inside the block {sum(0 <= t <= pos[-1] for t, pos in T)} of {len(J)}")
    for o, p, x, pos in J: print("  ", hex(o), "word", p, hexg(x), "-> word", target(p, x, 14, "word1"), "of", pos[-1], "" if target(p, x, 14, "word1") in pos else "NOT on a group")
