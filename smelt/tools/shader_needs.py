#!/usr/bin/env python3
"""What our shader compiler must support to run the shaders iOS binds most.

    shader_needs.py RUN_DIR --airdump BIN --work DIR [--since-frame 1245] [--top 15]   (Markdown report on stdout)

RUN_DIR holds `m0/*.m2vr` (a reims-vgpu recording) and `blobs/<sha256>` (the metallibs).
For every render pipeline state bound in range the script finds its vertex and fragment
functions *with their recorded function-constant values*, ranks the specialised pipelines by
`setRenderPipelineState:` binds, and for the top N runs BIN (a small Rust program over
metal2vulkan-air: decode, bind constants, SCCP, dead-code removal, pruning; it prints the
specialised IR and entry-point ABI) on each function. The IR text is written under --work (outside
every repository) and only counted here: intrinsics, types and widths, texture/sampler forms,
buffer accesses, control flow, varyings, colour outputs, in-place attachment reads.

GUEST DATA: blobs are Apple's code and the recording holds screen contents. This script prints
names, counts and feature lists only; never IR, constants or screen data.
"""
import argparse
import collections
import hashlib
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import m0_census as mc  # noqa: E402

# MTLDataType -> packed byte size (function constants).
DT_SIZE = {3: 4, 4: 8, 5: 12, 6: 16, 16: 2, 17: 4, 18: 6, 19: 8, 29: 4, 30: 8, 31: 12, 32: 16,
           33: 4, 34: 8, 35: 12, 36: 16, 37: 2, 38: 4, 39: 6, 40: 8, 41: 2, 42: 4, 43: 6, 44: 8,
           45: 1, 46: 2, 47: 3, 48: 4, 49: 1, 50: 2, 51: 3, 52: 4, 53: 1, 54: 2, 55: 3, 56: 4,
           81: 8, 82: 16, 83: 24, 84: 32, 85: 8, 86: 16, 87: 24, 88: 32}


def walk(run_dir, since):
    """-> (pso_uses Counter by pso key, spec table).  A pso key is
    (vspec, fspec, colours) where a spec is (lib sha, name, consts tuple)."""
    uses = collections.Counter()
    unresolved = collections.Counter()
    for stem, files in mc.segments_of(os.path.join(run_dir, "m0")).items():
        names, n, frames = {}, 0, 0
        lib, fn, pso = {}, {}, {}
        for kind, p in mc.records(files):
            if kind == 1:
                n += 1
                names[n] = bytes(p).decode("utf-8", "replace")
                continue
            if kind != 3:
                continue
            r = mc.Reader(p)
            sel = names.get(r.varint(), "?")
            if sel == "m2v.write":
                continue
            recv, res = r.varint(), r.varint()
            args = [r.value(names) for _ in range(r.varint())]
            if sel == "m2v.present":
                frames += 1
            elif sel == "newLibraryWithData:error:" and args and isinstance(args[0], tuple):
                lib[res] = args[0][1]
            elif sel.startswith("newLibraryWithSource"):
                lib[res] = "source"
            elif sel.startswith("newFunctionWithName") and args and res:
                consts = []
                if len(args) > 1 and isinstance(args[1], list):
                    for c in args[1]:
                        if not isinstance(c, dict):
                            continue
                        dt = c.get("dataType")
                        v = c.get("value") or []
                        size = DT_SIZE.get(dt)
                        consts.append((c.get("index"), dt, bytes(v[:size] if size else v).hex()))
                fn[res] = (lib.get(recv, "?"), args[0], tuple(sorted(consts, key=lambda x: (x[0] is None, x[0]))))
            elif sel.startswith("newRenderPipelineState") and args and isinstance(args[0], dict) and res:
                d = args[0]
                cols = []
                for item in d.get("colors") or []:
                    if isinstance(item, list) and len(item) == 2 and isinstance(item[1], dict):
                        c = item[1]
                        cols.append("c%s:%s%s" % (item[0], mc.fmt_name(c.get("pixelFormat")), "+blend" if c.get("blendingEnabled") else ""))
                pso[res] = (fn.get(mc.obj(d.get("vertex"))), fn.get(mc.obj(d.get("fragment"))), " ".join(cols))
            elif sel == "setRenderPipelineState:" and args and frames >= since:
                k = pso.get(mc.obj(args[0]))
                if k is None:
                    unresolved["pso"] += 1
                else:
                    uses[k] += 1
    return uses, unresolved


def spec_id(spec):
    return hashlib.sha256(repr(spec).encode()).hexdigest()[:12]


def dump(spec, airdump, run_dir, work):
    """Runs airdump once per specialised function; -> path of its text (outside the repo)."""
    out = os.path.join(work, "%s_%s.txt" % (spec[1], spec_id(spec)))
    if not os.path.exists(out):
        blob = os.path.join(run_dir, "blobs", spec[0])
        if not os.path.exists(blob):
            with open(out, "w") as f:
                f.write("ERR no blob\n")
        else:
            cargs = ["%d:%d:%s" % c for c in spec[2] if c[0] is not None and c[1] is not None]
            with open(out, "w") as f:
                subprocess.run([airdump, blob, spec[1]] + cargs, stdout=f, stderr=subprocess.STDOUT, timeout=600)
    return out


# ---------------------------------------------------------------- IR text analysis

REF = re.compile(r"%[ia]\d+")
SCALAR = r"(?:half|float|double|bfloat|i1|i8|i16|i32|i64)"
TYPE = re.compile(r"<(\d+) x (" + SCALAR + r")>|\b(" + SCALAR + r")\b")
SIDE = ("write", "discard", "atomic", "store", "fence", "barrier")


def parse_ir(ir):
    """-> (consts, decl, blocks: {bb: [insts]}, order) for the one defined function."""
    consts, decl = {}, {}
    for l in ir.split("\n"):
        m = re.match(r"^(c\d+) = (.*)$", l)
        if m:
            consts[m.group(1)] = m.group(2)
        m = re.match(r'^declare .* @(f\d+) "([^"]+)"', l)
        if m:
            decl[m.group(1)] = m.group(2)
    body = ir[ir.find("\ndefine "):]
    body = body[:body.find("\n}\n")]
    blocks, order, cur = {}, [], None
    for l in body.split("\n")[1:]:
        m = re.match(r"^(bb\d+):$", l)
        if m:
            cur = m.group(1)
            blocks[cur] = []
            order.append(cur)
        elif l.startswith("  ") and cur:
            l = l.strip()
            m = re.match(r"^(%i\d+) = (.*)$", l)
            dst, rest = (m.group(1), m.group(2)) if m else (None, l)
            blocks[cur].append((dst, rest))
    return consts, decl, blocks, order


def const_zero(tok, consts):
    """True / False if the operand is a known all-zero / nonzero constant, else None."""
    if tok in ("zeroinitializer", "0", "false"):
        return True
    if tok in ("1", "true"):
        return False
    if tok in consts:
        nums = re.findall(r"-?\d+", consts[tok].split("[", 1)[-1]) if "[" in consts[tok] else []
        if nums and "0x" not in consts[tok]:
            return all(int(x) == 0 for x in nums)
    return None


def fold(blocks, consts, decl):
    """Constant values of i1 results the canonicaliser left (icmp of constants, any/all of them)."""
    val = {}
    changed = True
    while changed:
        changed = False
        for insts in blocks.values():
            for dst, rest in insts:
                if not dst or dst in val:
                    continue
                m = re.match(r"^icmp (eq|ne) (?:<\d+ x i\d+>|i\d+) (\S+), (?:<\d+ x i\d+> |i\d+ )?(\S+)$", rest)
                if m:
                    za, zb = const_zero(m.group(2).rstrip(","), consts), const_zero(m.group(3), consts)
                    if za is not None and zb is not None and (za and zb):
                        val[dst] = m.group(1) == "eq"
                        changed = True
                    continue
                m = re.search(r"BoolReduce \{ all: (\w+).*\)\]\((%i\d+)\)", rest)
                if m and m.group(2) in val:
                    val[dst] = val[m.group(2)]
                    changed = True
    return val


def live_set(blocks, order, decl, val):
    succ = {}
    for bb in order:
        succ[bb] = []
        for dst, rest in blocks[bb]:
            m = re.match(r"^br (bb\d+)$", rest)
            if m:
                succ[bb] = [m.group(1)]
            m = re.match(r"^br (%i\d+|true|false|i1 \d), (bb\d+), (bb\d+)$", rest)
            if m:
                c = m.group(1)
                c = val.get(c, {"true": True, "false": False}.get(c))
                succ[bb] = [m.group(2)] if c is True else [m.group(3)] if c is False else [m.group(2), m.group(3)]
            if rest.startswith("switch "):
                succ[bb] = re.findall(r"bb\d+", rest)
    reach, stack = set(), [order[0]]
    while stack:
        b = stack.pop()
        if b in reach:
            continue
        reach.add(b)
        stack.extend(succ[b])
    defs, where = {}, {}
    for bb in order:
        if bb in reach:
            for dst, rest in blocks[bb]:
                if dst:
                    defs[dst] = rest
                    where[dst] = bb
    roots = []
    for bb in order:
        if bb not in reach:
            continue
        for dst, rest in blocks[bb]:
            if rest.startswith(("ret", "store")) or (rest.startswith("br %") and len(succ[bb]) == 2) or rest.startswith("switch"):
                roots.append(rest)
            elif "call" in rest:
                m = re.search(r"@(f\d+)", rest)
                n = decl.get(m.group(1), "") if m else ""
                if any(k in n for k in SIDE) or rest.startswith(("tail call void", "call void")):
                    roots.append(rest)
    live, work = set(), list(roots)
    while work:
        rest = work.pop()
        if rest.startswith("phi"):
            refs = [v for v, b in re.findall(r"\[(%[ia]\d+|\S+), (bb\d+)\]", rest) if b in reach]
        else:
            refs = REF.findall(rest)
        for r in refs:
            if r not in live:
                live.add(r)
                if r in defs:
                    work.append(defs[r])
    # Back edges (loops) by DFS over reachable blocks.
    back, seen, onstack = 0, set(), set()

    def dfs(b):
        nonlocal back
        seen.add(b)
        onstack.add(b)
        for s in succ[b]:
            if s in onstack:
                back += 1
            elif s not in seen:
                dfs(s)
        onstack.discard(b)
    sys.setrecursionlimit(100000)
    dfs(order[0])
    condbr = sum(1 for bb in reach if len(set(succ[bb])) > 1)
    return reach, roots, live, defs, back, condbr


def first_type(s):
    m = TYPE.search(s)
    if not m:
        return None
    if m.group(1):
        return "%sx%s" % (m.group(2), m.group(1))
    return m.group(3)


def elem(t):
    return t.split("x")[0] if t and "x" in t else t


def analyse(path):
    """-> (Counter of features, ABI dict) or ({'ERR': ..}, None)."""
    text = open(path, errors="replace").read()
    if "=== IR\n" not in text:
        return {"ERR": text.split("\n")[0][4:].split("(")[0].strip()[:80]}, None
    ep, ir = text.split("=== IR\n", 1)
    consts, decl, blocks, order = parse_ir(ir)
    val = fold(blocks, consts, decl)
    reach, roots, live, defs, back, condbr = live_set(blocks, order, decl, val)
    f = collections.Counter()
    f["cf:loop"] += back
    f["cf:branch"] += condbr
    nphi = 0
    for d in live:
        rest = defs.get(d)
        if rest is None:
            continue
        if rest.startswith("phi"):
            inc = {v for v, b in re.findall(r"\[(%[ia]\d+|\S+), (bb\d+)\]", rest) if b in reach}
            if len(inc) > 1:
                nphi += 1
                f["cf:phi(%s)" % elem(first_type(rest))] += 1
            continue
        mcall = re.search(r"call [^@]*@(f\d+)(?: \[air (\w+)\((.*)\)\])?", rest)
        if mcall:
            name = decl.get(mcall.group(1), mcall.group(1))
            kind, det = mcall.group(2), mcall.group(3) or ""
            if kind == "Texture":
                op = re.search(r"op: (\w+)(?: \{ ([^}]*)\})?", det)
                dim = re.search(r"dim: (\w+)", det)
                tx = re.search(r"elem: (\w+), lanes: (\d)", det)
                key = "tex:%s %s" % (op.group(1), dim.group(1) if dim else "")
                if op.group(2):
                    key += " (%s)" % op.group(2).replace("compare: false, ", "").strip()
                if tx:
                    key += " -> %sx%s" % (tx.group(1).lower(), tx.group(2))
                f[key] += 1
            else:
                base = re.sub(r"^air\.(fast_)?", "", name)
                f["call:" + base] += 1
            continue
        op = rest.split()[0]
        if op in ("getelementptr", "extractelement", "insertelement", "shufflevector", "extractvalue",
                  "insertvalue", "freeze"):
            f["move:" + op] += 0  # free data movement, not a GPU operation of its own
            continue
        if op == "load":
            t = first_type(rest[5:])
            ptr = REF.findall(rest)
            f["load:%s" % t] += 1
            continue
        if op == "select":
            f["op:select(%s)" % elem(first_type(rest.split(",", 1)[1]))] += 1
            continue
        if op in ("fcmp", "icmp"):
            body = re.sub(r"^(f|i)cmp (\w+ )*?(oeq|one|olt|ole|ogt|oge|ueq|une|ult|ule|ugt|uge|ord|uno|eq|ne|slt|sle|sgt|sge|true|false) ", "", rest)
            f["op:%s(%s)" % (op, elem(first_type(body)))] += 1
            continue
        if op in ("fpext", "fptrunc", "zext", "sext", "trunc", "sitofp", "uitofp", "fptosi", "fptoui", "bitcast"):
            src = first_type(rest[len(op):])
            dst = first_type(rest.split(" to ")[-1]) if " to " in rest else None
            f["cvt:%s %s->%s" % (op, elem(src), elem(dst))] += 1
            continue
        t = first_type(rest[len(op):])
        f["op:%s(%s)" % (op, elem(t))] += 1
        if t and "x" in t:
            f["width:%s" % t] += 1
    # Entry-point ABI (only parameters the live body reads).
    abi = {"varyings": [], "vattrs": [], "buffers": [], "textures": [], "samplers": 0, "colours": [], "colour_in": [],
           "builtins": [], "outputs_v": []}
    for l in ep.split("\n"):
        l = re.sub(r"UserKey\(\[[\d, ]+\]\)", "UserKey", l)
        m = re.match(r"^P ParamBinding \{ param: (\d+), role: (\w+)", l)
        if m:
            pid, role = "%a" + m.group(1), m.group(2)
            used = pid in live
            ty = re.search(r'ty: ArgTypeInfo \{[^}]*name: Some\("([^"]+)"\)', l)
            ty = ty.group(1) if ty else "?"
            if not used:
                continue
            if role == "FragmentInput":
                it = re.search(r"interpolation: (\w+)(?: \{ sampling: (\w+), perspective: (\w+) \})?", l)
                interp = it.group(1) if it.group(1) == "Flat" else "%s/%s%s" % (it.group(1), it.group(2), "" if it.group(3) == "true" else "/noperspective")
                abi["varyings"].append((ty, interp))
            elif role == "VertexInput":
                abi["vattrs"].append(ty)
            elif role == "Buffer":
                sp = re.search(r"space: (\w+)", l).group(1)
                abi["buffers"].append((sp, ty))
            elif role == "Texture":
                abi["textures"].append(ty)
            elif role == "Sampler":
                abi["samplers"] += 1
            elif role == "ColorInput":
                abi["colour_in"].append(ty)
            elif role == "Builtin":
                b = re.search(r"role: Builtin\((\w+)", l).group(1)
                abi["builtins"].append(b)
        m = re.match(r"^O OutputBinding \{ field: (\d+), role: (\w+)", l)
        if m:
            ty = re.search(r'ty: ArgTypeInfo \{[^}]*name: Some\("([^"]+)"\)', l)
            ty = ty.group(1) if ty else "?"
            if m.group(2) == "RenderTarget":
                abi["colours"].append((re.search(r"attachment: Const\((\d+)\)", l).group(1), ty))
            else:
                it = re.search(r"interpolation: (\w+)(?: \{ sampling: (\w+), perspective: (\w+) \})?", l)
                abi["outputs_v"].append((m.group(2), ty, (it.group(1) + ("" if not it.group(3) or it.group(3) == "true" else "/noperspective")) if it else ""))
    return f, abi


# ---------------------------------------------------------------- need items
# Status: C = compiler supports it (smelt-shaderc lowers and selects it);
#         H = hardware encoding decoded (pvr/*NOTES.md), compiler lacks it;
#         P = hardware encoding partly known; U = hardware encoding unknown.
STATUS = {
    "f32 add/mul/fma/min/max, uniform sources": "C",
    "uniform (constant buffer) loads": "C",
    "colour output unorm8 (BGRA8)": "C",
    "vertex attribute read": "H",
    "position write": "H",
    "f32 arithmetic on computed values (temporaries)": "U",
    "varying write (vertex)": "P",
    "varying read, no-perspective": "P",
    "varying read, perspective": "P",
    "varying read, flat": "P",
    "fixed-function blending": "P",
    "device buffer loads": "P",
    "2D texture sample": "P",
    "texture sample with bias/lod/offset": "U",
    "sampler state": "U",
    "texture size query": "U",
    "f16 arithmetic": "U",
    "f16<->f32 conversion": "U",
    "int<->float / int width conversion": "U",
    "integer arithmetic (i8/i16)": "U",
    "fdiv / reciprocal": "U",
    "sqrt/rsqrt/log2": "U",
    "compare + select": "U",
    "saturate/clamp": "P",
    "dot / mix / fabs": "P",
    "derivatives (fwidth)": "U",
    "discard": "U",
    "branches (non-uniform control flow)": "U",
    "loops": "U",
    "colour output RGBA16Float / half": "U",
    "colour output R32Float": "U",
    "several render targets written": "U",
    "in-place attachment read [[color(n)]]": "U",
}


def needs(f, abi):
    n = set()
    for k, v in f.items():
        if not v:
            continue
        typ = k[k.find("(") + 1:k.find(")")] if "(" in k else ""
        if k.startswith("op:f") and k[3:].split("(")[0] in ("fadd", "fmul", "fsub", "fneg"):
            n.add("f16 arithmetic" if typ == "half" else "f32 arithmetic on computed values (temporaries)")
        elif k.startswith("op:fdiv"):
            n.add("fdiv / reciprocal")
            if typ == "half":
                n.add("f16 arithmetic")
        elif k.startswith(("op:fcmp", "op:icmp", "op:select")):
            n.add("compare + select")
        elif k.startswith("op:"):
            n.add("integer arithmetic (i8/i16)" if typ in ("i8", "i16") else "f32 arithmetic on computed values (temporaries)")
        elif k.startswith("cvt:"):
            n.add("f16<->f32 conversion" if k.split()[0] in ("cvt:fpext", "cvt:fptrunc") else "int<->float / int width conversion")
        elif k.startswith("call:"):
            c = k[5:]
            if "f16" in c:
                n.add("f16 arithmetic")
            if c.startswith("convert"):
                n.add("int<->float / int width conversion")
            elif c.startswith(("fma", "fmax", "fmin")):
                n.add("f32 arithmetic on computed values (temporaries)")
            elif c.startswith(("saturate", "clamp")):
                n.add("saturate/clamp")
            elif c.startswith(("dot", "mix", "fabs")):
                n.add("dot / mix / fabs")
            elif c.startswith(("sqrt", "rsqrt", "log")):
                n.add("sqrt/rsqrt/log2")
            elif c.startswith("fwidth"):
                n.add("derivatives (fwidth)")
            elif c.startswith("discard"):
                n.add("discard")
            elif c.startswith(("any", "all")):
                n.add("compare + select")
            else:
                n.add("call:" + c)
        elif k.startswith("tex:"):
            if k.startswith("tex:Sample"):
                n.add("2D texture sample")
                n.add("sampler state")
                if "Bias" in k or "Level" in k or "offset: true" in k:
                    n.add("texture sample with bias/lod/offset")
                if "f16" in k:
                    n.add("f16 arithmetic")
            elif k.startswith("tex:Query"):
                n.add("texture size query")
            else:
                n.add(k)
        elif k.startswith("load:"):
            pass
        elif k == "cf:branch" or k.startswith("cf:phi"):
            n.add("branches (non-uniform control flow)")
        elif k == "cf:loop":
            n.add("loops")
    if any(b[0] == "Constant" for b in abi["buffers"]):
        n.add("uniform (constant buffer) loads")
    if any(b[0] != "Constant" for b in abi["buffers"]):
        n.add("device buffer loads")
    if abi["vattrs"]:
        n.add("vertex attribute read")
    for o in abi["outputs_v"]:
        n.add("position write" if o[0] == "Position" else "varying write (vertex)")
    for ty, it in abi["varyings"]:
        n.add("varying read, flat" if it == "Flat" else "varying read, no-perspective" if "noperspective" in it else "varying read, perspective")
        if "half" in ty:
            n.add("f16<->f32 conversion")
    if abi["colour_in"]:
        n.add("in-place attachment read [[color(n)]]")
    for att, ty in abi["colours"]:
        if "half" in ty:
            n.add("f16<->f32 conversion")
    if len(abi["colours"]) > 1:
        n.add("several render targets written")
    if abi["textures"] or abi["samplers"]:
        n.add("2D texture sample")
    return n


def colour_needs(cols, frag_abi):
    """Pass-side needs from the attachment formats the fragment function writes."""
    n = set()
    fmts = dict(re.findall(r"c(\d+):(\w+)", cols))
    for att, ty in (frag_abi["colours"] if frag_abi else []):
        fm = fmts.get(att, "?")
        n.add({"BGRA8Unorm": "colour output unorm8 (BGRA8)", "RGBA8Unorm": "colour output unorm8 (BGRA8)",
               "RGBA16Float": "colour output RGBA16Float / half", "R32Float": "colour output R32Float"}.get(fm, "colour output " + fm))
    if "+blend" in cols:
        n.add("fixed-function blending")
    return n


def short(spec):
    return "%s[%s]" % (spec[1], spec_id(spec)[:6]) if spec else "-"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("run_dir")
    ap.add_argument("--airdump", required=True)
    ap.add_argument("--work", required=True)
    ap.add_argument("--since-frame", type=int, default=1245)
    ap.add_argument("--top", type=int, default=15)
    a = ap.parse_args()
    os.makedirs(a.work, exist_ok=True)
    uses, unresolved = walk(a.run_dir, a.since_frame)
    total = sum(uses.values()) + sum(unresolved.values())
    print("binds in range: %d (unresolved pso: %d), specialised pipeline states: %d" % (total, sum(unresolved.values()), len(uses)))
    top = uses.most_common(a.top)
    rows = []
    unreadable = collections.Counter()
    for i, (k, n) in enumerate(top):
        v, fr, cols = k
        feats, abis, need = {}, {}, set()
        ok = True
        for st, spec in (("vertex", v), ("fragment", fr)):
            if not spec or spec[0] in ("?", "source"):
                unreadable["%s: no library blob (%s)" % (short(spec), spec[0] if spec else "-")] += n
                ok = False
                continue
            f, abi = analyse(dump(spec, a.airdump, a.run_dir, a.work))
            if abi is None:
                unreadable["%s: %s" % (short(spec), f["ERR"])] += n
                ok = False
                continue
            feats[st], abis[st] = f, abi
            need |= needs(f, abi)
        if ok:
            need |= colour_needs(cols, abis.get("fragment"))
        rows.append((i + 1, n, v, fr, cols, feats, abis, need if ok else None))
    md = []
    w = md.append
    w("| # | binds | % | vertex [spec] | fragment [spec] | colours | V ops | F ops | varyings (type, interp) | F textures | colour outs | colour in |")
    w("|---|---|---|---|---|---|---|---|---|---|---|---|")
    for i, n, v, fr, cols, feats, abis, need in rows:
        def ops(st):
            f = feats.get(st)
            return "?" if f is None else str(sum(x for kk, x in f.items() if kk.startswith(("op:", "call:", "tex:", "cvt:"))))
        fa = abis.get("fragment") or {"varyings": [], "textures": [], "colours": [], "colour_in": []}
        vy = ", ".join("%s %s" % (t, it.replace("Smooth/Center", "smooth").replace("/noperspective", " nopersp")) for t, it in fa["varyings"]) or "-"
        w("| %d | %d | %.1f | %s | %s | %s | %s | %s | %s | %s | %s | %s |" % (
            i, n, 100.0 * n / total, short(v), short(fr), cols, ops("vertex"), ops("fragment"), vy,
            len(fa["textures"]), " ".join("c%s:%s" % c for c in fa["colours"]) or "-", len(fa["colour_in"])))
    # Feature -> binds of top pipelines needing it.
    fb = collections.Counter()
    for r in rows:
        if r[7] is not None:
            for x in r[7]:
                fb[x] += r[1]
    w("")
    w("### Need list (binds of the top %d that need each feature)" % a.top)
    w("")
    w("| feature | binds needing it | % of all binds | status |")
    w("|---|---|---|---|")
    for x, b in sorted(fb.items(), key=lambda t: -t[1]):
        w("| %s | %d | %.1f | %s |" % (x, b, 100.0 * b / total, STATUS.get(x, "U?")))
    # Greedy cumulative table: each step adds the pipeline that unlocks most binds per new feature.
    have = {x for x, st in STATUS.items() if st == "C"}
    left = [r for r in rows if r[7] is not None]
    done, cum = [], 0
    w("")
    w("### Cumulative: features added in order, and the share of all %d UI binds that could then run" % total)
    w("")
    w("| step | features added | pipelines now complete | cumulative binds | % |")
    w("|---|---|---|---|---|")
    base = [r for r in left if r[7] <= have]
    for r in base:
        cum += r[1]
        left.remove(r)
    w("| 0 | (what the compiler has: %s) | %s | %d | %.1f |" % (", ".join(sorted(have)), " ".join("#%d" % r[0] for r in base) or "none", cum, 100.0 * cum / total))
    step = 0
    while left:
        best = max(left, key=lambda r: (r[1] / max(1, len(r[7] - have)), -len(r[7] - have)))
        add = best[7] - have
        have |= add
        now = [r for r in left if r[7] <= have]
        for r in now:
            cum += r[1]
            left.remove(r)
        step += 1
        w("| %d | %s | %s | %d | %.1f |" % (step, "; ".join("%s (%s)" % (x, STATUS.get(x, "U?")) for x in sorted(add)) or "-",
                                         " ".join("#%d" % r[0] for r in now), cum, 100.0 * cum / total))
    if unreadable:
        w("")
        w("Not analysed (binds): " + "; ".join("%s = %d" % kv for kv in unreadable.items()))
    print("\n".join(md))
    # Per-pipeline needs, for the first-target choice.
    print()
    for r in rows:
        if r[7] is not None:
            print("#%d needs %d: %s" % (r[0], len(r[7]), "; ".join("%s(%s)" % (x, STATUS.get(x, "U?")) for x in sorted(r[7]))))


if __name__ == "__main__":
    main()
