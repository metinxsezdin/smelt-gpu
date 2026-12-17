"""Shared helpers for the ALU work (ISA-ALU-NOTES.md): program finder for dumpsmall dumps, field access, field search.
No vendor bytes are stored here; captures stay in the scratchpad (memisa/, alu/)."""
import glob, os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import dis  # noqa: E402  (read-only use: groups, gint, get, put, hexg)

SCRATCH = [os.environ.get("PVR_SCRATCH", ""),
           "/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad",
           "/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17"]
def scratch(sub):
    for s in SCRATCH:
        if s and os.path.exists(os.path.join(s, sub)): return os.path.join(s, sub)
    raise SystemExit(f"{sub} not found in the scratchpad (set PVR_SCRATCH)")

# ---------------------------------------------------------------- finder (port of the memisa find.py / ext.py rule)
END = {0x8000031c, 0x8000071c}
def maps(f):
    """dumpsmall file -> [(address, bytes)]"""
    b = open(f, "rb").read(); q = 0; M = []
    while q + 16 <= len(b):
        a, s = struct.unpack_from("<QQ", b, q); M.append((a, b[q + 16:q + 16 + s])); q += 16 + s
    return M
def find(f):
    """PDS data block: word +0x00 = last USC word >> 2, +0x10 = start >> 2. Returns [(pds map, offset, code map, page offset,
    code bytes, pds words +0x00..+0x1c)]. The 8 words are kept so +0x14 (probable register count) can be read."""
    M = maps(f); C = []
    for a, m in M:
        W = struct.unpack(f"<{len(m) // 4}I", m)
        for i in range(0, len(W) - 8, 4):
            w0, w4 = W[i], W[i + 4]
            if 0x1000 < w4 and 0 < w0 - w4 < 600:
                n = (w0 - w4 + 1) * 4; po = (w4 * 4) & 0xfff
                for a2, m2 in M:
                    for base in range(po, len(m2) - n + 1, 0x1000):
                        c = m2[base:base + n]
                        if struct.unpack_from("<I", c, n - 4)[0] in END and all(struct.unpack_from("<I", c, k)[0] for k in range(0, n, 4)):
                            C.append((a, i * 4, a2, base, c, W[i:i + 8]))
    return C
def program(f):
    """(code bytes, pds words) of the shader in one dump; the copy at page offset 0x3280 wins when there are several."""
    C = find(f)
    if not C: return None, None
    u = {}
    for c in C: u.setdefault(c[4], []).append(c)
    pick = [k for k, v in u.items() if any(x[3] == 0x3280 for x in v)] or list(u)
    k = pick[0]; return k, u[k][0][5]
def load_dir(d):
    """{name: (code, pds words)} for every NAME.bin in d."""
    R = {}
    for f in sorted(glob.glob(os.path.join(d, "*.bin"))):
        c, w = program(f)
        if c: R[os.path.basename(f)[:-4]] = (c, w)
    return R

# ---------------------------------------------------------------- groups and fields
G = dis.groups; gint = dis.gint; get = dis.get; put = dis.put; hexg = dis.hexg
def groups(code): return G(code)[0]
def is_mem(g): return g[0] & 0xff == 0x4e
# Fields used in ISA-ALU-NOTES.md (bits counted from bit 0 of the group, little endian)
DST = (19, 41, 53, 59)            # ALU destination, 8-/12-byte integer forms (the "4c" family): measured as described in the notes
SRC_A = (15, 38, 37)              # first source of add/sub (ISA-NOTES)
SRC_B = (6, 16, 17, 36)           # second source of add/sub/mul (ISA-NOTES)
MUL_A = (42, 61, 57, 74)          # first source of mul; bit 74 = weight 8 (batch 3 products, k = 7 only)
ST_DATA = (25, 26)                # store: first data register (low 2 bits; higher bits not seen yet)
ST_S = (52, 54, 55, 56)           # store: register numbered like the start-group field (bit 53 always set with it)
START_V = (4, 24, 33, 42)         # start group 4b06a306...: register field, same value as ST_S
ADDR_F = (42, 43, 44, 45, 50)     # memory group: address register (ISA-NOTES "F")
LD_C = (61, 62, 63); LD_TAG = (58, 59, 60); CNT = tuple(range(73, 79))

def find_fields(samples, nbits, names):
    """samples: [(group int, {name: value})]. For every group bit, the (name, value bit) it always equals, if any.
    Returns ({name: [group bit for value bit 0, 1, ...] (None = not determined)}, constant bits, unexplained bits)."""
    F = {n: {} for n in names}; const, unexpl = [], []
    for p in range(nbits):
        col = [g >> p & 1 for g, _ in samples]
        if len(set(col)) == 1: const.append(p); continue
        hit = [(n, s) for n in names for s in range(8) if all(c == (q[n] >> s & 1) for c, (_, q) in zip(col, samples))]
        if hit:
            for n, s in hit: F[n].setdefault(s, []).append(p)
        else: unexpl.append(p)
    out = {}
    for n in names:
        if not F[n]: continue
        top = max(F[n]); out[n] = [F[n].get(s) for s in range(top + 1)]
    return out, const, unexpl
