#!/usr/bin/env python3
"""Minimal next capture batch for what the solver left partial/confounded. Writes (not run):
  $PVRSP/solver/jobs.txt      texture-state jobs, cap6 line syntax (keys checked against cap6/jobs.txt)
  $PVRSP/solver/alu_rows.json ALU spec rows in alu_gen.py shape (name, fam, m, srcs) for the alu_gen/alu_capture path
Rule: each job changes ONE var from the cap6 base line, to values the captures have not shown (>= 3 values total)."""
import json, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run, tex

BASE = 'va tex=1 texw=4 texh=4 pattern=grad'
# var -> values to add (field reaches >= 3 distinct values; confounded pairs varied alone)
TEX = {'addru': [2, 3], 'addrv': [1, 3], 'aniso': [2, 8], 'maxlod': ['1.0', '2.0'], 'lodbias': ['-1.0', '0.5'],
       'magf': []}   # magf: 1 bit, 2 values is the maximum; already seen
ALU = [  # one source or the destination moved at a time, other operands fixed (float 4-byte forms, conversions 96b)
    ('fmul', 'm', [9, 11, 13]), ('fmul', 'a', [1, 2, 4]), ('fmul', 'b', [1, 2, 4]),
    ('fadd', 'm', [1, 9, 11]), ('fadd', 'a', [1, 2, 4]), ('fadd', 'b', [1, 2, 4]),
    ('fma', 'c', [1, 2, 4]), ('f2u', 'm', [1, 2, 5])]

def main():
    res = run.main([]); P = tex.PVRSP
    keys = set(re.findall(r'(\w+)=', open(os.path.join(P, 'cap6/jobs.txt')).read()))
    L = ['# solver next batch (pvr/tools/solver/nextjobs.py): texture state fields left partial or confounded; NOT run',
         '# no expect= : the picture is not predicted; the image/sampler words are the measurement']
    for v, vals in TEX.items():
        assert v in keys, v
        for x in vals:
            n = f"sv_{v}_{str(x).replace('.', 'p').replace('-', 'm')}"
            L.append(f"{n} {BASE} {v}={x} dir=tex/{n}")
    open(os.path.join(P, 'solver/jobs.txt'), 'w').write('\n'.join(L) + '\n')
    rows = []
    for fam, var, vals in ALU:
        for x in vals:
            m, srcs = 0, [3, 5, 6][:3 if fam == 'fma' else 1 if fam == 'f2u' else 2]
            if var == 'm': m = x
            else: srcs['abc'.index(var)] = x
            rows.append(dict(name=f"sv_{fam}_{var}{x}", fam=fam, m=m, srcs=srcs))
    json.dump(rows, open(os.path.join(P, 'solver/alu_rows.json'), 'w'), indent=0)
    print(f"wrote {len(L) - 2} texture jobs to {P}/solver/jobs.txt, {len(rows)} ALU rows to {P}/solver/alu_rows.json")

if __name__ == '__main__': main()
