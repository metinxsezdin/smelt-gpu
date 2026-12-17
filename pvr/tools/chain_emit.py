"""Emit the 13-sample dependent-chain fragment program (SAMPLE-NOTES 6.7) from roles + register fields, and compare it
with captures word for word. Group templates are single groups with their register fields cleared (no whole vendor
program here); A, C come from the literal layout: register = 7 + index in [u1 v1 u2 v2 w1 w0, u_k v_k w_(k-1) for
k = 3..N-1, w_(N-1)]. python3 chain_emit.py FILE.va.ta3d [--lits-from-capture]"""
import os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import flow as F  # noqa: E402

FA = [6, 12, 20, 19, 29, 28]; FA1 = [10, 12, 20, 19, 29, 28]; FB = [22, 32, 38, 50]; FC = [14, 21, 25, 27, 37, 39]; FD = [4, 16, 24]
def gi(ws): return sum(w << 32 * i for i, w in enumerate(ws))
def put(v, bits, n):
    for s, k in enumerate(bits): v = v & ~(1 << k) | (n >> s & 1) << k
    return v
def grp(rest, A=None, B=0, C=0, D=0, a_bits=FA):
    ws = [int(x, 16) for x in rest.split()]; v = gi(ws)
    for b in FC: v &= ~(1 << b)
    if A is not None: v = put(v, a_bits, A)
    v = put(put(put(v, FB, B), FC, C), FD, D)
    return [(v >> 32 * i) & 0xffffffff for i in range(len(ws))]
def word(s): return [int(x, 16) for x in s.split()]
# sample group per step position (fixed: these do not change with offsets or weights in chainu13 / chaind13)
SMP = ["3008303e c2400920", "242ca03e c2408900", "3008b03e c2600902"] + \
      ["302c203e c2400920", "200cb03e c2408900", "302ca03e c2600900", "300c303e c2400920", "202ca03e c2408900", "300cb03e c2600900"] * 2
def regs(n):
    lay = ["u1", "v1", "u2", "v2", "w1", "w0"] + [x for k in range(3, n) for x in (f"u{k}", f"v{k}", f"w{k - 1}")] + [f"w{n - 1}"]
    return {r: 7 + i for i, r in enumerate(lay)}
def emit(n=13, R=None):
    R = R or regs(n); P = []
    P.append(word("a011804c")); P.append(word(SMP[0]))
    P.append(grp("04000609 80400800", 2, 0, R["u1"], 4)); P.append(grp("04800609 80400a00", 2, 1, R["v1"], 5))
    P.append(word(SMP[1]))
    P.append(grp("04000609 00000802 80000600", 2, 4, R["u2"], 0)); P.append(grp("04000609 00000802 80000608", 2, 5, R["v2"], 1))
    w1, w0 = R["w1"], R["w0"]
    P += [grp("040407ad 8040080c", w1, 0, 0, 0), grp("040407ad 8040080c", w1, 1, 0, 1), grp("0400068d 80400808", w1, 6, 0, 4), grp("0400068d 80400808", w1, 7, 0, 5),
          grp("04040729 80400818", w0, 0, 0, 0), grp("04040729 80400818", w0, 1, 1, 1), grp("04000609 80400808", w0, 2, 4, 7), grp("04800609 80400808", w0, 3, 5, 6)]
    P.append(word(SMP[2]))
    for k in range(3, n):
        P.append(grp("04000609 80400800", 2, 0, R[f"u{k}"], 4)); P.append(grp("04000609 80400800", 2, 1, R[f"v{k}"], 5))
        w = R[f"w{k - 1}"]
        if k < n - 1:
            P += [grp("04040729 80400818", w, 0, 0, 0), grp("04040729 80400818", w, 1, 1, 1), grp("04000609 80400808", w, 2, 7, 7),
                  grp("04800609 80400a08" if (k - 1) % 2 == 0 else "04800609 80400808", w, 3, 6, 6)]
        else:  # sums of the second-last sample (fixed special form)
            P += [grp("04000609 8000081a", w, 0, 0, 1), grp("04040729 80400818", w, 1, 1, 1), grp("44008609 80400808", 0, 2, 7, 7), grp("44848729 80400808", 0, 3, 6, 0)]
        P.append(word(SMP[k]))
    wl = R[f"w{n - 1}"]
    P += [grp("8c085601", wl, 0, 0, 0, FA1), grp("04000601 00000818 80000508", wl, 1, 1, 0), grp("44008601 80400808", 1, 2, 7, 1), grp("04800601 00400a18 80000500", wl, 3, 0, 1)]
    P += [word("800101dc"), word("8013686a"), word("8000031c")]
    return P
def roles(n=13):
    r = ["prologue", "sample 0", "coord 1x", "coord 1y", "sample 1", "coord 2x", "coord 2y"] + [f"sum 1+0 {c}" for c in range(8)] + ["sample 2"]
    for k in range(3, n): r += [f"coord {k}x", f"coord {k}y"] + [f"sum {k - 1}.{c}" for c in range(4)] + [f"sample {k}"]
    return r + [f"sum {n - 1}.{c}" for c in range(4)] + ["end dc", "write", "end"]
if __name__ == "__main__":
    g = F.fsegs(sys.argv[1])[0][1]; P = emit(); ro = roles()
    miss = [(i, ro[i] if i < len(ro) else "?", " ".join("%08x" % w for w in (P[i] if i < len(P) else [])), " ".join("%08x" % w for w in g[i]) if i < len(g) else "")
            for i in range(max(len(P), len(g))) if i >= len(P) or i >= len(g) or list(P[i]) != list(g[i])]
    print(f"{len(g)} captured groups, {len(P)} emitted, {max(len(P), len(g)) - len(miss)} hit, {len(miss)} miss")
    for m in miss: print("  MISS %3d %-12s emit %-28s cap %s" % m)
