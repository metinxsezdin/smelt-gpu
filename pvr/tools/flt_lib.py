"""Shared helpers for the float / compare / branch / load batch (pvr/FLT-NOTES.md).
No vendor bytes are stored here; captures stay in the scratchpad (alu/, flt/).
- f32 arithmetic for the expected results (correctly rounded add/sub/mul/fma via f64 or math.fma + one rounding)
- frozen field rules (integer: ISA-ALU-NOTES; float: ISA-FRAG-NOTES 3.3 + ISA-ALU-NOTES batch 4 training fit)
- program loading with a fallback finder, op-group extraction (alu_ana2 rule F1, made an assertion), field fit/predict"""
import math, os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import alu_lib as L  # noqa: E402

SPDEF = "/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad"
SP = os.environ.get("PVR_SCRATCH") or SPDEF

# ------------------------------------------------------------------ f32 model
def f32(x):
    """round a Python float (f64) to the nearest f32 (ties to even); overflow -> inf"""
    try: return struct.unpack("<f", struct.pack("<f", x))[0]
    except OverflowError: return math.copysign(math.inf, x)
def bits(x): return struct.unpack("<I", struct.pack("<f", f32(x)))[0]
def flt(u): return struct.unpack("<f", struct.pack("<I", u & 0xffffffff))[0]
def fadd(a, b): return f32(a + b)          # f64 has > 2*24+2 bits: one f64 op then f32 rounding is correctly rounded
def fsub(a, b): return f32(a - b)
def fmul(a, b): return f32(a * b)
def ffma(a, b, c): return f32(math.fma(a, b, c))   # exact for the dyadic inputs used here (no double rounding)
def fmin(a, b): return a if a < b else b
def fmax(a, b): return a if a > b else b
def ftz(x): return 0.0 * x if x != 0 and abs(x) < 2.0 ** -126 else x
def ulps(u, w):
    """distance in f32 ulps between two bit patterns (sign-magnitude order)"""
    k = lambda x: x if x < 0x80000000 else 0x80000000 - x
    return abs(k(u) - k(w))

# Input pattern written by the patched comp (FLT-NOTES "comp patch"): word i = f32 bits of PAT(i).
# Small dyadic values (multiples of 1/16 in [-7.8, 7.9]), never 0, never denormal, so add/mul/fma of 2-3 of them is
# exact in f32; the low 3 bits of the word (loop counts) vary with i. The C code uses the same formula.
def pat_val(i): return ((i * 37 + 11) % 251 - 125) / 16.0 or 0.0625
def pat_word(i): return bits(pat_val(i))
PAT_C = "for (int i_ = 0; i_ < 1024; i_++) { int k_ = (i_ * 37 + 11) % 251 - 125; float f_ = k_ ? k_ / 16.0f : 0.0625f; memcpy(&p[i_], &f_, 4); }"

# ------------------------------------------------------------------ frozen rules
# Integer (ISA-ALU-NOTES, written before batch 4 except add-a weight 8 = bit 40, a batch 4 training fit)
INT_RULES = {
    "add": {"dst": [[19], [41], [53], [59]], "a": [[15], [38], [37], [40]], "b": [[6], [16], [17], [36]]},
    "mul": {"dst": [[19], [41], [53], [59]], "a": [[42], [61], [57], [74]], "b": [[6], [16], [17], [36]]},
}
# Float, written down 2026-12-17 BEFORE scoring the batch 4 float held-outs (FLT-NOTES section 1):
# slots A = 6, 12, 20; B = 22, 32, 38; C = 14, 21, 25 (ISA-FRAG-NOTES 3.3, fragment code); mul = A*B, add = A+C,
# fma = A*B+C; dst = 4, 16, 24 (ISA-ALU-NOTES batch 4, training fit). Weight 8 of any slot: unknown (None).
FLT_SLOTS = {"A": [[6], [12], [20]], "B": [[22], [32], [38]], "C": [[14], [21], [25]], "dst": [[4], [16], [24]]}
FLT_FORM = {"mul": ("A", "B"), "add": ("A", "C"), "fma": ("A", "B", "C")}
FLT_OPBITS = {"mul": (7,), "add": (13,), "fma": (), "min": (13, 17, 44, 53), "max": (13, 17, 44, 53, 48)}
FLT_NEG = {"A": 47, "C": 52}        # fragment code: negate A / negate C
FRAG_CONST = {2.0: 0, 1.0: 1, 0.5: 2, 0.25: 6, 0.3: 8, 0.125: 9, 0.75: 13}   # fragment constant index table

def flt_fields(kind, order):
    """field dict {dst, a, b[, c]} for float op kind with the source->slot order chosen ('lohi' or 'hilo')"""
    sl = FLT_FORM[kind]; F = {"dst": FLT_SLOTS["dst"]}
    names = ["a", "b", "c"][:len(sl)]
    ab = list(sl[:2]) if order == "hilo" else list(sl[:2])[::-1]
    for n, s in zip(names, ab + list(sl[2:])): F[n] = FLT_SLOTS[s]
    return F

# ------------------------------------------------------------------ programs
def program(f):
    """(code, pds words) via alu_lib; fallback for code with zero words (branches): accept the PDS block rule with
    only the END check, prefer page offset 0x3280."""
    c, w = L.program(f)
    if c: return c, w
    M = L.maps(f); best = None
    for a, m in M:
        W = struct.unpack(f"<{len(m) // 4}I", m)
        for i in range(0, len(W) - 8, 4):
            w0, w4 = W[i], W[i + 4]
            if 0x1000 < w4 and 0 < w0 - w4 < 2000:
                n = (w0 - w4 + 1) * 4; po = (w4 * 4) & 0xfff
                for a2, m2 in M:
                    for base in range(po, len(m2) - n + 1, 0x1000):
                        cc = m2[base:base + n]
                        if struct.unpack_from("<I", cc, n - 4)[0] in L.END:
                            if best is None or base == 0x3280: best = (cc, W[i:i + 8])
    return best if best else (None, None)

def is_end(g): return g[0] & 0xff == 0x1c and len(g) == 1
ST_DATA3 = (25, 26, 27)
def store_regs(g, N):
    """[(group index, first register, count)] of the last memory groups summing to N (stores), data bits 25-27"""
    mem = [i for i, x in enumerate(g) if L.is_mem(x)]; out = []; n = 0
    for i in reversed(mem):
        v = L.gint(g[i]); c = L.get(v, L.CNT); out.insert(0, (i, L.get(v, ST_DATA3), c)); n += c
        if n >= N: break
    return out

def parts(code, N):
    """(op groups between last load and first store, shell (memory group hex), store list, all groups).
    alu_ana2 rule F1; end groups are never op groups (asserted)."""
    g = L.groups(code); mem = [i for i, x in enumerate(g) if L.is_mem(x)]
    st = store_regs(g, N); sti = [i for i, _, _ in st]
    loads = [i for i in mem if i not in sti]; lo = max(loads) if loads else -1
    ops = [g[i] for i in range(lo + 1, sti[0]) if not L.is_mem(g[i]) and not is_end(g[i])] if sti else []
    assert not any(is_end(x) for x in ops)
    return ops, tuple(L.hexg(g[i]) for i in mem), st, g

def regs_of(st):
    R = []
    for _, r, c in st: R += [r + k for k in range(c)]
    return R

def fit(rows, names):
    """fields per name fitted on rows [(group int, q)]; each name on the rows that have it"""
    F = {}; un = set()
    for n in names:
        tr = [r for r in rows if n in r[1]]
        if len(tr) < 2: continue
        f, c, u = L.find_fields(tr, NB, [n]); F.update(f); un |= set(u)
    return F, sorted(un)
NB = 128

def predict(F, tmpl, q):
    """put q into fields F of tmpl; None if a needed bit has no field bit or two claims collide (alu_ana rule)"""
    v = tmpl; set_ = {}
    for n, bl in F.items():
        if n not in q: continue
        for s in range(max(q[n].bit_length(), len(bl))):
            if s >= len(bl) or not bl[s]:
                if q[n] >> s & 1: return None
                continue
            for p in bl[s]:
                b = q[n] >> s & 1
                if set_.setdefault(p, b) != b: return None
                v = L.put(v, (p,), b)
    return v
