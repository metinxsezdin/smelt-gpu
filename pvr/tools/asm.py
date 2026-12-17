"""Assembles our own programs into the batch 3 shader, runs them with asmrun on the phone and checks the results.
A test is (name, base shader, [operation groups], expected t(r) or None). The groups go before the eight multiplies,
where r0..r7 (registers 1..8) are all live; the shader then stores t to v[256+b] and r_k*(0x1001+34k) to v[288+32k+b]."""
import os, subprocess, sys
from paths import D
M = 0xffffffff
def seed(i):
    i = (i + 1) * 0x9E3779B1 & M; i ^= i >> 15; i = i * 0x85EBCA77 & M; return i ^ i >> 13
V = [seed(i) for i in range(1024)]
HEAD = bytes.fromhex("5b46830e02080080c04c8e381d301108192a0c844e8905001e2608388011800000020080")
F = {"shl": ((25, 36, 44, 47), (13, 17, 34, 29), "783000490510b2a5"), "and": ((25, 36, 44, 47), (13, 17, 34, 29), "783000000418b6a5"),
     "mul": ((42, 61, 57), (6, 16, 17, 36), "602c121001001003990a0c84"), "sub": ((15, 38, 37), (6, 16, 17, 36), "404c921020009001980a2c84")}
def op(name, a, b, neg=None):
    """Operation with register numbers a, b in the first and second field. sub: neg 2 = a-b, 1 = b-a."""
    fa, fb, t = F[name]; n = len(t) // 2; v = int.from_bytes(bytes.fromhex(t), "little")
    assert a < 1 << len(fa) and b < 1 << len(fb)
    for bits, x in ((fa, a), (fb, b)) + ((((84, 85), neg),) if neg else ()):
        for s, k in enumerate(bits): v = v & ~(1 << k) | (x >> s & 1) << k
    return v.to_bytes(n, "little")
# Memory groups (ISA-NOTES "Loads and stores"; fields tested by predicting vendor code, never run as our own code).
LD = "4e8905001e020c188005800000020080"    # vendor load of v[b+32k], 2 elements (nld_2); registers as the vendor chose them
ST = "4e450400180e0818f007800000020080" # vendor store v[b+32k], 3 elements (nst_3)
def _mem(t, cnt, words, stride, f=None):
    v = int.from_bytes(bytes.fromhex(t), "little")
    for bits, x in ((tuple(range(73, 79)), cnt), ((87, 88, 89), words), (tuple(range(98, 114)), stride)) + ((((42, 43, 44, 50), f),) if f is not None else ()):
        assert 0 <= x < 1 << len(bits)
        for s, k in enumerate(bits): v = v & ~(1 << k) | (x >> s & 1) << k
    return v.to_bytes(16, "little")
def ld(cnt, stride, words=1):
    """Load group: cnt elements of `words` 32-bit words, `stride` bytes apart. Other bits copied from nld_2."""
    return _mem(LD, cnt, words, stride)
def st(cnt, f, stride=128, words=1):
    """Store group of the nst_3 form with count and the 'f' field (equal to the f bits of the program's load)."""
    return _mem(ST, cnt, words, stride, f)
CODES = None
def code(base):
    global CODES
    if CODES is None:
        import gzip; CODES = {l.split()[0]: bytes.fromhex(l.split()[1]) for l in gzip.open(D + "isa_codes3.txt.gz", "rt")}
    return CODES[base]
def build(base, groups):
    c = code(base); a = code("and_0_1").rstrip(b"\0"); assert c[:36] == HEAD
    new = HEAD + b"".join(groups) + a[40:]; assert len(new) <= 256
    return new.ljust(256, b"\0")
def run(tests, tmp):
    os.makedirs(tmp, exist_ok=True); R = "/data/local/tmp/pvrt"; L = []
    for n, base, g, e in tests:
        open(f"{tmp}/{n}.old", "wb").write(code(base)); open(f"{tmp}/{n}.new", "wb").write(build(base, g))
        L.append(f"echo T {n}; timeout 20 ./asmrun spv3/{base}.spv asm/{n}.old asm/{n}.new 2>&1 | tail -1; [ $(ps -A -o NAME | grep -c ^libikernel) = 0 ] || exit 9")
    open(f"{tmp}/run.sh", "w").write(f"cd {R}; chmod 755 asmrun\n" + "\n".join(L) + "\n")
    q = dict(check=True, capture_output=True, text=True)
    subprocess.run(["adb", "shell", f"rm -rf {R}/asm"], **q); subprocess.run(["adb", "push", D + "build/asmrun", R + "/"], **q)
    subprocess.run(["adb", "push", tmp, R + "/asm"], **q)
    out = subprocess.run(["adb", "shell", f"sh {R}/asm/run.sh"], capture_output=True, text=True).stdout.splitlines()
    res = {out[i][2:]: out[i + 1] for i in range(len(out) - 1) if out[i].startswith("T ")}; W = {}
    for n, base, g, e in tests:
        s = res.get(n, "no output")
        if not s.startswith("WORDS"): print(f"{n}: {s[:100]}"); continue
        w = W[n] = [int(x, 16) for x in s.split()[1:]]
        side = all(w[288 + 32 * k + b] == V[32 * k + b] * (0x1001 + 34 * k) & M for k in range(8) for b in range(32)) and w[:256] == V[:256] and w[544:] == V[544:]
        t = "" if e is None else "t OK" if all(w[256 + b] == e([V[32 * k + b] for k in range(8)]) & M for b in range(32)) else "t WRONG"
        print(f"{n}: {t} rest {'OK' if side else 'CHANGED'}")
    return W
# ---- Additions 2026-12-17 (ISA-ALU-NOTES.md): destination register, add, store data register. Nothing below is run yet.
DST = (19, 41, 53, 59)  # ALU destination, 8-/12-byte integer forms; 0 = t. Weights 1, 2, 4 tested on vendor code, 8 (bit 59) one sample
ST_DATA = (25, 26)      # store: register of the first stored element (registers 0-3 only; higher bits unknown)
def _set(g, bits, x):
    v = int.from_bytes(g, "little"); assert 0 <= x < 1 << len(bits)
    for s, k in enumerate(bits): v = v & ~(1 << k) | (x >> s & 1) << k
    return v.to_bytes(len(g), "little")
def setbits(g, bits):
    """Set the listed bits (e.g. 45, the wait/order bit of dependent chains) in a group."""
    v = int.from_bytes(g, "little")
    for k in bits: v |= 1 << k
    return v.to_bytes(len(g), "little")
def alu(name, a, b, d=0, neg=None, extra=()):
    """sub, mul or add with register numbers a, b and destination register d (0 = t, as op()).
    add [inf]: the first 8 bytes of the 12-byte sub with the end bit (63) set (vendor op_add/op_sub pair); no negate bits."""
    if name == "add": g = _set(op("sub", a, b)[:8], (63,), 1)
    else: g = op(name, a, b, neg)
    return setbits(_set(g, DST, d), extra)
def st_data(g, n):
    """Store group with its data register field (bits 25-26) set to n. Bits 52-56 are never touched."""
    assert g[0] == 0x4e and len(g) == 16
    return _set(g, ST_DATA, n)
def build_st(base, groups, data):
    """build() with the store data register of the (only) store set to `data`."""
    c = build(base, groups); n = len(c.rstrip(b"\0")); i = n - 8 - 16   # store = last 16 bytes before the two end groups
    assert c[i] == 0x4e and c[n - 8:n] == bytes.fromhex("1c0b00801c030080")
    return c[:i] + st_data(c[i:i + 16], data) + c[i + 16:]
