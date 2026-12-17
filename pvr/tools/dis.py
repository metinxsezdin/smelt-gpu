"""Disassembler for PowerVR D-Series (Pixel 10 Pro) USC code, as far as it is decoded. See pvr/ISA-NOTES.md.
Usage: python3 dis.py HEX... | python3 dis.py -f FILE [OFFSET [LENGTH]] | python3 dis.py --test

Rules (measured, HANDOVER.md batch 3 and later):
- code is 32-bit little-endian words; bit 31 set ends a group (1-4 words).
- a group is shown as decoded only if every bit outside the listed fields equals the pattern's template.
  Field values never seen on the phone are printed with '?'. Anything else is 'unknown' with its raw words;
  if one pattern of the same length differs in at most 6 bits outside its fields, those bits are named
  ('closest'): that is a comparison, not a decode.
Bits are numbered from bit 0 of the first byte of the group (little endian), as in asm.py."""
import struct, sys

def groups(code):
    """Split into groups; returns (list of tuples of words, leftover words without an end bit)."""
    g, c = [], []
    for (x,) in struct.iter_unpack("<I", code[:len(code) // 4 * 4]):
        c.append(x)
        if x >> 31: g.append(tuple(c)); c = []
    return g, c

def gint(g): return sum(x << 32 * i for i, x in enumerate(g))
def gbytes(g): return b"".join(struct.pack("<I", x) for x in g)
def hexg(g): return " ".join(struct.pack("<I", x).hex() for x in g)
def get(v, bits): return sum((v >> k & 1) << s for s, k in enumerate(bits) if k >= 0)   # k = -1: bit absent, always 0
def put(v, bits, n):
    for s, k in enumerate(bits): v = v & ~(1 << k) | (n >> s & 1) << k
    return v
def H(s): return int.from_bytes(bytes.fromhex(s), "little")

def reg(n, dread=False):
    """Register number n of a source field, printed as Rn. In the batch 3 shader R1..R8 hold its r0..r7 (measured);
    vendor programs allocate registers differently, so Rn is a number, not a GLSL variable. 0 reads t (measured);
    0 with bits 7+24 reads D (measured). Numbers above 8 were never run."""
    if dread: return "D" if n == 0 else f"R{n}?+D-bits"
    return "t" if n == 0 else f"R{n}" if n <= 8 else f"R{n}?"

# Shift amount selector of the 8-byte shl/shr with a constant (batch 2; bits 13,17,29,34,35,39,48; 29 amounts measured).
SEL = (13, 17, 29, 34, 35, 39, 48)
SHIFT = {"1000100": 1, "0010100": 2, "1010010": 3, "1100100": 4, "0000101": 5, "0001100": 6, "1110110": 7, "1110100": 8,
         "0000011": 9, "0111110": 10, "1111110": 11, "0011010": 12, "1111010": 13, "0000001": 14, "1100110": 15, "1111100": 16,
         "1010101": 17, "0100001": 18, "1110010": 19, "0111100": 21, "0111111": 22, "0101010": 23, "0010000": 24, "1001010": 26,
         "1000101": 27, "0001001": 28, "1100001": 29, "1011111": 30, "0100010": 31}
# Constant selector of the 8-byte add form (batch 2; bits 6,16,17,36,48; one program per constant). -1 is x-1.
ADDSEL = (6, 16, 17, 36, 48)
ADDK = {0b00001: 1, 0b01101: 2, 0b10010: 3, 0b11101: 4, 0b11011: 7, 0b01110: 8, 0b00111: 16, 0b10000: 24, 0b00010: 255, 0b00100: -1}

# Memory groups (memisa batch, ISA-NOTES "Loads and stores"): count of elements, 32-bit words per element, byte stride.
MEMF = {"cnt": tuple(range(73, 79)), "wrd": (87, 88, 89), "str": tuple(range(98, 114))}
MEMR = (42, 43, 44, 50)   # 'f': same value in the load and the store of one program; meaning not known (address register?)

# name, template (hex bytes as in the dumps), fields {name: bits}, seen values {name: set} (None = any seen), source
P = [
    ("shl", "783000490510b2a5", {"a": (25, 36, 44, 47), "b": (13, 17, 34, 29)}, {}, "batch 3 (56 programs) + asm runs"),
    ("and", "783000000418b6a5", {"a": (25, 36, 44, 47), "b": (13, 17, 34, 29)}, {}, "batch 3 (50 programs) + asm runs"),
    ("and.short", "78100282", {"a": (25,), "b": (13, 17, -1, 29)}, {}, "batch 3, 4-byte form (3 pairs)"),
    ("mul", "602c121001001003990a0c84", {"a": (42, 61, 57), "b": (6, 16, 17, 36), "dread": (7, 24), "w45": (45,)}, {}, "batch 3 (56) + asm runs"),
    ("sub", "404c921020009001980a2c84", {"a": (15, 38, 37), "b": (6, 16, 17, 36), "neg": (84, 85), "dst": (4, 9, 43), "dread": (7, 24), "w45": (45,)},
     {"neg": {1, 2}, "dst": {0, 7}}, "batch 3 (56) + asm runs"),
    ("shl.k", "78ba0149" "2900b2a5", {"k": SEL}, {}, "batch 2 shl 1-31 (29 programs), source not decoded"),
    ("shr.k", "78aa6114" "6828b6a5", {"k": SEL}, {}, "batch 2 shr 1-31 (29 programs), source not decoded"),
    ("add.k", "f04c907800009081", {"k": ADDSEL}, {}, "batch 2 add constants (one program per constant), source not decoded"),
    ("ld", "4e890500" "1e020c18" "80058000" "00020080", MEMF, {"cnt": set(range(1, 17)) - {12}, "wrd": {1, 2, 3}, "str": {1, 12, 16, 32, 64, 128, 256, 512, 896, 1024}},
     "memisa batch: loads v[b+s*k], k<n (34 programs); fields tested by prediction (21 of 21)"),
    ("st", "4e450400" "180e0818" "f0078000" "00020080", dict(MEMF, f=MEMR), {"cnt": set(range(3, 9)), "wrd": {1}, "str": {128}, "f": {3, 5, 6, 7, 8}},
     "memisa batch: stores v[b+32k]=..., k<n (nst/sts 3-8); count and f tested by prediction (10 of 10)"),
    # fragment output conversion (rawtri fragment program + 12 vendor variants): one float shared register (S, bits 14/21/25)
    # -> one unorm8 byte of the pixel; the byte follows the form (R/G/B/A below). S predicted f01-f03 exactly (6 of 6 words).
    ("fcvt.r", "238f0604" "00084080", {"s": (14, 21, 25)}, {"s": {1, 2, 3, 4}}, "fragment G0 form"),
    ("fcvt.g", "238f0604" "00084000" "00050080", {"s": (14, 21, 25)}, {"s": {1, 2, 3, 4}}, "fragment G1 form"),
    ("fcvt.b", "038e0204" "00084080", {"s": (14, 21, 25)}, {"s": {1, 2, 3, 4}}, "fragment G2 form"),
    ("fcvt.a", "038e8204" "00084000" "00050080", {"s": (14, 21, 25)}, {"s": {1, 2, 3, 4}}, "fragment G3 form"),
    ("end", "1c070080", {}, {}, "last group of every driver block and batch 1/2 shader"),
    ("end", "1c030080", {}, {}, "last group of batch 3 shaders (after 1c0b0080)"),
]
# exact groups whose place is known but not their meaning
NOTE = {0x80000b1c: "  (before 1c030080 instead of 1c070080 when the last memory group has bit 8 set: 126 of 126)"}
PAT = [(n, H(t), len(t) // 2, f, s, src) for n, t, f, s, src in P]

def fmt(name, f, v):
    if name == "end": return "end of program (measured: last group; meaning of bits 8-11 unknown)"
    if name in ("shl.k", "shr.k"):
        k = "".join(map(str, (v >> b & 1 for b in SEL))); n = SHIFT.get(k)
        return f"{name[:3]} x, #{n}" if n is not None else f"{name[:3]} x, #? (selector {k} not seen)"
    if name in ("ld", "st"):
        d = {k: get(v, b) for k, b in f.items()}; sn = dict((x[0], x[3]) for x in P)[name]
        q = lambda k: f"{d[k]}" + ("" if d[k] in sn[k] else "?")
        s = f"{name}   count={q('cnt')} words={q('wrd')} stride={q('str')}B"
        if name == "st": s += f" f={q('f')}"
        return s + "  (other registers fixed as in the vendor form, not decoded)"
    if name.startswith("fcvt"):
        k = get(v, f["s"]); return f"fcvt pixel.{name[-1]} = unorm8(sh{k})" + ("" if 1 <= k <= 4 else "  (S not seen)")
    if name == "add.k":
        n = ADDK.get(get(v, ADDSEL)); return f"add x, #{n}" if n is not None else f"add x, #? (selector {get(v, ADDSEL):05b} not seen)"
    d = {k: get(v, b) for k, b in f.items()}
    dread = d.get("dread") == 3
    if d.get("dread") not in (None, 0, 3): return None   # one of bits 7/24 alone: never seen
    dst = "t" if not d.get("dst") else "D" if d["dst"] == 7 else f"dst?(bits 4,9,43={d['dst']:03b}, unseen)"
    a, b = reg(d["a"]), reg(d["b"], dread)
    if name == "sub":
        e = {2: f"{a} - {b}", 1: f"{b} - {a}"}.get(d["neg"], f"neg={d['neg']}? {a}, {b}")
    else:
        e = f"{a} {dict(shl='<<', mul='*').get(name, '&')} {b}"
    return f"{name.split('.')[0]:4} {dst} = {e}" + (" [bit45]" if d.get("w45") else "")

def decode(g):
    """Returns (text, known: bool)."""
    v, n = gint(g), 4 * len(g); best = None
    for name, t, ln, f, seen, src in PAT:
        if ln != n: continue
        m = 0
        for b in f.values():
            for k in b: m |= 1 << k if k >= 0 else 0
        diff = (v ^ t) & ~m
        if diff == 0:
            s = fmt(name, f, v)
            if s is not None: return s, True
        c = bin(diff).count("1")
        if best is None or c < best[0]: best = (c, name, [k for k in range(n * 8) if diff >> k & 1])
    s = f"unknown  op byte {g[0] & 0xff:02x}" + NOTE.get(v if n == 4 else None, "")
    if best and best[0] <= 6: s += f"  (closest: {best[1]}, other bits {best[2]})"
    return s, False

def dis(code, out=sys.stdout, base=0):
    g, rest = groups(code); pos = 0; known = 0
    for x in g:
        s, k = decode(x); known += k
        if out: print(f"{base + pos:6x}: {hexg(x):36} {s}", file=out)
        pos += 4 * len(x)
    if rest and out: print(f"{base + pos:6x}: {hexg(rest):36} (no end bit: not a complete group)", file=out)
    return known, len(g)

def selftest():
    import gzip, os, random; sys.path.insert(0, os.path.dirname(__file__)); import asm
    bad = 0
    # 1. asm.op -> decode gives back the same operation and register numbers (every pair 0..max)
    for name, (fa, fb, t) in asm.F.items():
        for a in range(1 << len(fa)):
            for b in range(1 << len(fb)):
                for neg in ((1, 2) if name == "sub" else (None,)):
                    s, k = decode(groups(asm.op(name, a, b, neg))[0][0])
                    ra, rb = reg(a), reg(b)
                    want = {2: f"{ra} - {rb}", 1: f"{rb} - {ra}"}[neg] if name == "sub" else f"{ra} {dict(shl='<<', mul='*').get(name, '&')} {rb}"
                    if not k or not s.endswith(want): bad += 1; print("asm round trip FAIL", name, a, b, neg, s)
    # 2. every batch 3 program: the inserted group decodes to the operation and registers in its name
    from asm import code; body = gbytes  # noqa
    C = {l.split()[0]: bytes.fromhex(l.split()[1]) for l in gzip.open(asm.D + "isa_codes3.txt.gz", "rt")}
    ref = [hexg(x) for x in groups(C["and_0_1"].rstrip(b"\0"))[0]]; ref.remove("78100282")
    n3 = 0
    for nm, c in sorted(C.items()):
        op, i, j = nm.split("_"); i, j = int(i), int(j)
        ins = [x for x in groups(c.rstrip(b"\0"))[0] if hexg(x) not in ref]
        if len(ins) != 1: bad += 1; print("batch 3: not one inserted group", nm); continue
        s, k = decode(ins[0]); lo, hi = (i, j) if op == "shl" else (min(i, j), max(i, j))
        # name OP_I_J: ri is register I+1 in this shader; sub_i_j computes ri - rj
        R = lambda x: f"R{x + 1}"
        want = {"shl": f"{R(i)} << {R(j)}", "and": f"{R(lo)} & {R(hi)}", "mul": f"{R(lo)} * {R(hi)}", "sub": f"{R(i)} - {R(j)}"}[op]
        if not k or not s.endswith(want) or not s.split()[0].startswith(op): bad += 1; print("batch 3 FAIL", nm, s, "want", want)
        n3 += 1
    # 3. memory groups: vendor groups (memisa batch) decode to the count/words/stride of their GLSL, and asm.ld/st round trip
    M = [("4e8905001e020c18801f800000020080", "ld   count=15 words=1 stride=128B"), ("4e8905001e020c188003000104000080", "ld   count=1 words=2 stride=1B"),
         ("4e8905001e020c188005800000080080", "ld   count=2 words=1 stride=512B"), ("4e8905001e020c1880058000000e0080", "ld   count=2 words=1 stride=896B"),
         ("4e45040018160818f00b800000020080", "st   count=5 words=1 stride=128B f=5"), ("4e45040018020c18f011800000020080", "st   count=8 words=1 stride=128B f=8")]
    M += [(asm.ld(n, s).hex(), f"ld   count={n} words=1 stride={s}B") for n, s in ((2, 12), (16, 1024), (9, 128))]
    M += [(asm.st(n, f).hex(), f"st   count={n} words=1 stride=128B f={f}") for n, f in ((3, 3), (7, 7), (8, 8))]
    for h, want in M:
        s, k = decode(groups(bytes.fromhex(h))[0][0])
        if not k or not s.startswith(want + " "): bad += 1; print("memory FAIL", h, s, "want", want)
    print(f"self-test: asm round trip, {n3} batch 3 programs and {len(M)} memory groups, {bad} failures")
    return bad

if __name__ == "__main__":
    a = sys.argv[1:]
    if a[:1] == ["--test"]: sys.exit(1 if selftest() else 0)
    if a[:1] == ["-f"]:
        b = open(a[1], "rb").read(); o = int(a[2], 0) if len(a) > 2 else 0; n = int(a[3], 0) if len(a) > 3 else len(b) - o
        dis(b[o:o + n], base=o)
    else: dis(bytes.fromhex("".join(a).replace(" ", "")))
