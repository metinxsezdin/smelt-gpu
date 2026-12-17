#!/usr/bin/env python3
"""One call for an own rawtex input: program, literals, uniforms, texture, expected picture in; input folder + checks out.

  ownjob.py OUT --base BASE --expect P --why TEXT [--tol 2] [--prog VA FILE]... [--lit K hex,..] [--mem VA hex,..]...
            [--fill SZ32] [--ref PASSDIR]... [--rawtex-host BIN] [--own-input BIN]

BASE: a mkk03 base of a vendor capture (scratchpad only). Steps, in this order, each refusing on failure:
  1. OUT must not exist. prediction.txt ('PREDICT <P> ...' + TEXT) and prediction.sha256 are written FIRST.
  2. own_input BASE OUT/ours (smelt-cmd example): our program words (--prog), literals (--lit), uniform / texel words
     (--mem, e.g. texel i of the 4x4 texture at 0x8000370000 + 4 i), our own texture; report in ours.report.
  3. dry run on the host build of rawtex (--dry --kick --guest 0x8000370000 --expect P --tol T): dry_ours.txt must
     say 'CLEANUP done, 0 errors'.
  4. strict ptrcheck (--strict-spm --spm-alloc 0x8000373000:0x1000) and pageclass.py against the passing inputs (--ref).
  5. README.txt: inputs, the words that differ from BASE, the checks, the run form. No phone script is written.
Vendor data in the inputs: never into the repository.
"""
import sys
sys.path = [x for x in sys.path if x != sys.path[0]]  # tools/dis.py would shadow the standard dis module
import argparse, hashlib, os, re, subprocess  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))
SP = "/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad"


def main():
    a = argparse.ArgumentParser()
    a.add_argument("out"); a.add_argument("--base", required=True); a.add_argument("--expect", required=True)
    a.add_argument("--why", required=True); a.add_argument("--tol", default="2")
    a.add_argument("--prog", nargs=2, action="append", default=[]); a.add_argument("--lit", nargs=2)
    a.add_argument("--mem", nargs=2, action="append", default=[]); a.add_argument("--fill", default=f"{SP}/sz32")
    a.add_argument("--ref", action="append", default=[]); a.add_argument("--rawtex-host", default=f"{SP}/n13chk/rawtex_host")
    a.add_argument("--own-input", default=f"{REPO}/smelt/target/debug/examples/own_input")
    o = a.parse_args()
    refs = o.ref or [f"{SP}/hmasm/a2"]
    if os.path.exists(o.out):
        sys.exit(f"refused: {o.out} exists (one folder per input)")
    if not re.fullmatch(r"[0-9a-f]{8}", o.expect):
        sys.exit("refused: --expect P as 8 lowercase hex digits (ABGR word, as captri expect)")
    os.makedirs(o.out)
    p = f"PREDICT {o.expect} (ABGR word, as captri expect), tol {o.tol}\n{o.why}\n"
    open(f"{o.out}/prediction.txt", "w").write(p)
    open(f"{o.out}/prediction.sha256", "w").write(hashlib.sha256(p.encode()).hexdigest() + "  prediction.txt\n")
    cmd = [o.own_input, o.base, f"{o.out}/ours", "--fill", o.fill]
    for va, f in o.prog: cmd += ["--prog", va, os.path.abspath(f)]
    if o.lit: cmd += ["--lit", *o.lit]
    for va, w in o.mem: cmd += ["--mem", va, w]
    r = subprocess.run(cmd, capture_output=True, text=True)
    open(f"{o.out}/ours.report", "w").write(r.stdout + r.stderr)
    if r.returncode: sys.exit(f"refused: own_input failed, see {o.out}/ours.report")
    r = subprocess.run([o.rawtex_host, "--dry", "--kick", "--guest", "0x8000370000", "--expect", o.expect, "--tol", o.tol],
                       cwd=f"{o.out}/ours", capture_output=True, text=True)
    dry = r.stdout + r.stderr; open(f"{o.out}/dry_ours.txt", "w").write(dry)
    checks = []
    if "CLEANUP done, 0 errors" not in dry: sys.exit("refused: dry run without 'CLEANUP done, 0 errors' (dry_ours.txt)")
    checks.append("dry run: CLEANUP done, 0 errors")
    r = subprocess.run([sys.executable, f"{HERE}/ptrcheck.py", "--strict-spm", "--spm-alloc", "0x8000373000:0x1000", f"{o.out}/ours"],
                       capture_output=True, text=True)
    open(f"{o.out}/ptrcheck.txt", "w").write(r.stdout + r.stderr)
    if r.returncode: sys.exit("refused: strict ptrcheck (ptrcheck.txt)")
    checks.append("strict ptrcheck: ok")
    r = subprocess.run([sys.executable, f"{HERE}/pageclass.py", f"{o.out}/ours", *refs], capture_output=True, text=True)
    open(f"{o.out}/pageclass.txt", "w").write(r.stdout + r.stderr)
    if r.returncode: sys.exit("refused: pageclass (pageclass.txt)")
    checks.append("pageclass: ok against " + " ".join(refs))
    rep = open(f"{o.out}/ours.report").read()
    diffs = [l for l in rep.splitlines() if l.startswith(("DIFF", "TOTAL", "PROG", "MEM", "TEXTURE"))]
    open(f"{o.out}/README.txt", "w").write(
        f"Own rawtex input (ownjob.py). Prepared only: no phone script.\nBase: {o.base}\nWhy / model: {o.why}\n"
        f"Prediction (hashed first): {o.expect}, tol {o.tol}\nInput: ours/\n" + "\n".join(diffs) + "\n"
        + "\n".join(checks) + f"\nRun form: rawtex --kick --guest 0x8000370000 --expect {o.expect} --tol {o.tol}\n")
    print(f"OK {o.out}: " + "; ".join(checks))


if __name__ == "__main__":
    main()
