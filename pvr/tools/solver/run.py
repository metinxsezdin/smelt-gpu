#!/usr/bin/env python3
"""Run the field solver on every record set; write the full table (with offsets/tables) to $PVRSP/solver/fields.json
and print the summary. usage: run.py [alu|tex|all]  (records are cached in $PVRSP/solver/*.json; delete to rebuild)"""
import json, os, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import core, tex, alu

PVRSP = tex.PVRSP
ALU_POOL = {'iadd': 'int', 'isub': 'int', 'iadd16': 'int', 'iaddk': 'iaddk', 'imul': 'imul', 'ineg': 'ineg',
            'imad': 'imad', 'fadd': 'fadd', 'fnadd': 'fadd', 'faadd': 'fadd', 'faddk': 'faddk', 'fneg': 'fneg',
            'fabs': 'fabs', 'fmul': 'fmul', 'fmul16': 'fmul', 'fnmul': 'fmul', 'fmulk': 'fmulk', 'fma': 'fma',
            'fmac': 'fma', 'fmap': 'fmap', 'u2f': 'cvt', 'i2f': 'cvt', 'f2u': 'cvt', 'f2i': 'cvt'}

def score(r): return (sum(f['status'] == 'decoded' for f in r['fields']), -len(r['unknown']))

def run_alu():
    R = alu.records(); out = {}
    # 8-byte forms = first 8 bytes of the 12-byte forms (ISA-ALU-NOTES): pools are cut to their shortest member
    keys = sorted({(ALU_POOL.get(x['fam'], x['fam']), 0) for x in R})
    for pool, nb in keys:
        best = None
        for h in range(4):
            rs = [x for x in R if x['h'] == h and ALU_POOL.get(x['fam'], x['fam']) == pool]
            if len(rs) < 3: continue
            nb = min(x['nbits'] for x in rs); rs = [dict(x, bits=x['bits'] & ((1 << nb) - 1)) for x in rs]
            # pooled families share one op form only if their op bits agree; family differences show up as noise
            r = core.solve([(x['vars'], x['bits']) for x in rs], nb, ['dst', 'a', 'b', 'c', 'lo', 'hi', 'K'])
            r['h'] = h; r['names'] = [x['name'] for x in rs]; r['dropped'] = None
            # leave-one-out: a single record that breaks fields is NAMED, never silently absorbed
            for i in range(len(rs)):
                if len(rs) < 8: break
                q = core.solve([(x['vars'], x['bits']) for j, x in enumerate(rs) if j != i], nb, ['dst', 'a', 'b', 'c', 'lo', 'hi', 'K'])
                if score(q)[0] >= score(r)[0] + 2:
                    q['h'] = h; q['names'] = [x['name'] for j, x in enumerate(rs) if j != i]; q['dropped'] = rs[i]['name']; r = q
            if best is None or score(r) > score(best): best = r
        if best: out['alu/%s/%db' % (pool, nb)] = best
    return out

def run_tex():
    R = tex.records(); out = {}
    for g, nb in (('image', 256), ('sampler', 128)):
        r = core.solve([(x['vars'], x[g]) for x in R], nb); r['names'] = [x['name'] for x in R]; out['tex/' + g] = r
    return out

def main(a):
    t = time.time(); what = a[0] if a else 'all'; res = {}
    if what in ('alu', 'all'): res.update(run_alu())
    if what in ('tex', 'all'): res.update(run_tex())
    json.dump(res, open(os.path.join(PVRSP, 'solver', 'fields.json'), 'w'), indent=0, default=str)
    for k, r in res.items():
        print(f"== {k}: {r['n']} records" + (f" (left out, breaks fields: {r['dropped']})" if r.get('dropped') else '') + (f" (store base h={r['h']})" if 'h' in r else '') +
              f", one-var pairs {sum(r['pairs'].values())}, noise bits {len(r['noise'])}, unknown bits {len(r['unknown'])}")
        for f in sorted(r['fields'], key=lambda f: f['status']):
            if f['values'] < 2: continue
            print(f"   {f['status']:8} {core.fmt(f)}  values={f['values']} ev={f['evidence']}" + (f" gaps={f['gaps']}" if f['gaps'] else '')
                  + (f" shared={f['shared']}" if f['shared'] else ''))
    print(f"time {time.time() - t:.2f}s")
    return res

if __name__ == '__main__': main(sys.argv[1:])
