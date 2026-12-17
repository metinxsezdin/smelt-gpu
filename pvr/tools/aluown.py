"""Our first programs with an ALU destination register (ISA-ALU-NOTES.md), for rawcompute --submit MASK CODE EXPECT.
usage: aluown.py OUTDIR      writes NAME.bin (256 bytes), NAME.txt (1024 expected words), NAME.alt (predicted RESULT
                             lines under the main and alternative hypotheses) and checks every program offline.
Shell: the batch 3 shader as in mkraw.py (start, address, load r0-r7 = R1-R8, our groups, 8 in-place multiplies
R_{k+1} *= 0x1001+34k, store t, R1..R8 to v[256+b], v[288+32k+b]). A result written to R_d shows up in product slot d-1.
Every program writes t first (sub t = R2 - R3 = r1 - r2), so t is known and a result that lands in t instead is visible.
rawcompute prints only the count of right words and the first wrong word, so each alternative is given as that line."""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import asm, dis
from asm import V, M, alu, build, build_st

C = [0x1001 + 34 * k for k in range(8)]
T0 = alu("sub", 2, 3, 0, 2)                   # t = R2 - R3 (proven form, same_sub_5_2 style)
def R(b):  # registers before our groups: R0 = t (unknown, overwritten by T0), R1..R8 = r0..r7
    return [None] + [V[32 * k + b] for k in range(8)]
R9 = lambda b: 0x0036f000 + 4 * b             # measured (ISA-NOTES runs 9-16, same VA 0x800036f000 in rawcompute)
R10, R11 = 0x80, 0x400

def run_model(ops, data=0, where=None):
    """ops: [(name, a, b, d, neg)] executed in order on R; where(d) maps the field value to the register really written
    (None = lost). Returns the 1024 words: t to v[256+b], products, store data register shifts the stored block."""
    w = V[:]; ops = [("sub", 2, 3, 0, 2)] + list(ops)   # T0 first, in every program
    for b in range(32):
        r = R(b) + [R9(b), R10, R11] + [None] * 4
        for name, a, bb, d, neg in ops:
            x, y = r[a], r[bb]
            v = {"sub": (x - y) if neg == 2 else (y - x), "mul": x * y, "add": x + y, "subab": x - y, "subba": y - x}[name] & M
            tgt = d if where is None or d == 0 else where(d)
            if tgt is not None: r[tgt] = v
        for k in range(8): r[k + 1] = r[k + 1] * C[k] & M
        for j in range(9):
            reg = data + j
            w[256 + 32 * j + b] = r[reg] if reg < len(r) and r[reg] is not None else None
    return w
def result_line(exp, got):
    """The line rawcompute would print if the GPU wrote `got` (None = unknown value) and we expected `exp`."""
    good = sum(1 for e, g in zip(exp, got) if g is not None and e == g)
    unk = sum(1 for e, g in zip(exp, got) if g is None)
    first = next((i for i, (e, g) in enumerate(zip(exp, got)) if g is None or e != g), None)
    s = f"RESULT words={good}" + (f"(+{unk} unknown)" if unk else "") + f" unchanged_t={int(got[256] == V[256])}"
    if first is not None: s = f"FIRST WRONG v[{first}] = {'????????' if got[first] is None else f'{got[first]:08x}'} expected {exp[first]:08x} / " + s
    return s
NOWHERE = lambda d: None
TO_T = lambda d: 0
P = []  # (name, groups, ops, store data, {alternative: (ops, data, where)}, what it changes)
def prog(name, ops, data=0, alts=(), extra=None, note=""):
    g = [T0] + [alu(n if n != "subab" else "sub", a, b, d, neg, extra or ()) for n, a, b, d, neg in ops]
    P.append((name, g, ops, data, dict(alts), note))
S7 = [("sub", 4, 5, 7, 2)]
prog("p01_sub_d7", S7, note="sub R7 = R4 - R5 (dst bits 19+41+53); first own write to a register other than t/D",
     alts=[("dst ignored, writes t", (S7, 0, TO_T)), ("lost / writes D", (S7, 0, NOWHERE)),
           ("field = register-1 (R6)", (S7, 0, lambda d: d - 1)), ("field = register+1 (R8)", (S7, 0, lambda d: d + 1))])
M7 = [("mul", 4, 5, 7, None)]
prog("p02_mul_d7", M7, note="mul R7 = R4 * R5 (only change: sub -> mul)",
     alts=[("dst ignored, writes t", (M7, 0, TO_T)), ("lost", (M7, 0, NOWHERE))])
A7 = [("add", 4, 5, 7, None)]
prog("p03_add_d7", A7, extra=(45,), note="add R7 = R4 + R5, 8-byte group with bit 45 as in all 11 vendor adds of batch 4",
     alts=[("computes a-b", ([("subab", 4, 5, 7, None)], 0, None)), ("computes b-a", ([("subba", 4, 5, 7, None)], 0, None)),
           ("dst ignored, writes t", (A7, 0, TO_T)), ("lost", (A7, 0, NOWHERE))])
MAD = [("mul", 4, 5, 7, None), ("sub", 2, 3, 0, 2), ("add", 7, 6, 7, None)]
prog("p04_mad_d7", MAD, extra=(45,), note="R7 = R4*R5; t = R2-R3 (spacer); R7 = R7 + R6; bit 45 in all three groups",
     alts=[("mul lost, or add reads stale R7 (= r6)", ([("add", 7, 6, 7, None)], 0, None)),
           ("add lost (R7 = R4*R5)", ([("mul", 4, 5, 7, None)], 0, None)), ("add computes R7 - R6", ([("mul", 4, 5, 7, None), ("subab", 7, 6, 7, None)], 0, None))])
for n in (1, 2, 3):
    prog(f"p0{4 + n}_st{n}", S7, data=n, note=f"p01 with store data register {n} (bits 25-26); element j = register {n}+j, R9-R11 = address regs",
         alts=[("field ignored (= p01)", (S7, 0, None)), ("nothing written (as runs 7/8)", None),
               ("data register in units of 2", (S7, 2 * n, None)), ("data register in units of 4", (S7, 4 * n, None))])
for d, bit in ((6, 19), (5, 41)):
    o = [("sub", 4, 5, d, 2)]
    alts = [(f"bit {b} has weight {wt} instead", (o, 0, (lambda wt, b: lambda _: 7 - wt)(wt, b))) for b, wt in ((19, 2), (19, 4), (41, 1), (41, 4), (53, 1), (53, 2)) if b == bit]
    prog(f"p{8 + (6 - d):02d}_sub_d{d}", o, note=f"p01 with bit {bit} cleared: sub R{d} = R4 - R5", alts=alts + [("lost", (o, 0, NOWHERE))])

S8 = [("sub", 4, 5, 8, 2)]
prog("p10_sub_d8", S8, note="sub R8 = R4 - R5 with bit 59 alone (weight 8: one vendor sample, the k=7 product of this shader)",
     alts=[("bit 59 ignored, writes t", (S8, 0, TO_T)), ("lost (e.g. weight 16 -> R16)", (S8, 0, NOWHERE)),
           ("weight 8 but the result lands in R7", (S8, 0, lambda d: 7))])

def check(name, code, groups):
    """Offline checks: group split and decode, length, end groups, store untouched in 52-56, writes in the result block."""
    errs = []
    n = len(code.rstrip(b"\0"))
    if not 164 <= n <= 216 or n % 4: errs.append(f"length {n} outside the run range 164-216")
    gs = dis.groups(code[:n])[0]
    if sum(len(g) for g in gs) * 4 != n: errs.append("groups do not cover the code")
    raw = [b"".join(w.to_bytes(4, "little") for w in g) for g in gs]
    if raw[-2:] != [bytes.fromhex("1c0b0080"), bytes.fromhex("1c030080")]: errs.append("end groups")
    if b"".join(raw[3:3 + len(groups)]) != b"".join(groups): errs.append("our groups not at the expected place")
    base = build("sub_3_4", [])  # reference shell: memory groups must be identical except store bits 25-26
    bref = [b"".join(w.to_bytes(4, "little") for w in g) for g in dis.groups(base.rstrip(b"\0"))[0]]
    mem = [g for g in raw if g[0] == 0x4e]; mref = [g for g in bref if g[0] == 0x4e]
    if mem[0] != mref[0]: errs.append("load changed")
    diff = int.from_bytes(mem[-1], "little") ^ int.from_bytes(mref[-1], "little")
    if diff & ~((1 << 25) | (1 << 26)): errs.append(f"store changed outside 25-26: {diff:x}")
    if any(diff >> k & 1 for k in range(52, 57)): errs.append("store bits 52-56 touched")
    for g in groups:  # each of our groups must be exactly a known sub/mul/add with some dst (and maybe bit 45)
        forms = [alu(o, x, y, d, ng, e) for o in (("sub", "mul") if len(g) == 12 else ("add",)) for x in range(8) for y in range(16)
                 for d in range(16) for ng in ((1, 2) if o == "sub" else (None,)) for e in ((), (45,))]
        if g not in forms: errs.append(f"group {g.hex()} is not a known sub/mul/add form")
    print(f"  dis {name}: " + " | ".join(str(dis.decode(dis.groups(g)[0][0])) for g in groups[1:]))
    # address check: the store writes count 9, stride 128 from v[256+b]: words 256..543 of the 1024-word result buffer
    return errs

if __name__ == "__main__":
    out = sys.argv[1]; os.makedirs(out, exist_ok=True); good = 0
    for name, groups, ops, data, alts, note in P:
        code = build_st("sub_3_4", groups, data) if data else build("sub_3_4", groups)
        exp = run_model(ops, data)
        assert None not in exp
        errs = check(name, code, groups)
        open(f"{out}/{name}.bin", "wb").write(code)
        open(f"{out}/{name}.txt", "w").write("\n".join(f"{x:08x}" for x in exp) + "\n")
        L = [f"{name}: {note}", f"  code {len(code.rstrip(bytes(1)))} bytes, our groups: {' '.join(g.hex() for g in groups)}" + (f", store data {data}" if data else ""),
             f"  main hypothesis: RESULT words=1024 expected=1024 written_outside=0 unchanged_t=0"]
        for an, a in alts.items():
            got = V[:] if a is None else run_model(*a)
            L.append(f"  if {an}: {result_line(exp, got)}")
        lines = [l for l in L[3:]]
        dup = len(set(l.split(": ", 1)[1] for l in lines)) != len(lines) or any("words=1024 " in l and "FIRST" not in l for l in lines)
        if dup: errs.append("two hypotheses give the same RESULT line")
        L.append(f"  offline checks: {'OK' if not errs else '; '.join(errs)}")
        good += not errs
        open(f"{out}/{name}.alt", "w").write("\n".join(L) + "\n"); print("\n".join(L))
    print(f"checks: {good} of {len(P)} programs OK")
