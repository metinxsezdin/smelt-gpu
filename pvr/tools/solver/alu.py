"""ALU op-group records from the batch-4 captures ($PVRSP/alu/out, spec $PVRSP/alu/spv/spec.json).
Register vars (dst, a, b, c) come from the store map of alu_ana.samples(), i.e. through the hand-decoded store data
field (ST_DATA, bits 25-27): a dependency, not an independent measurement. K = integer/float constant index from spec."""
import glob, json, os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import alu_lib as L, alu_ana as A

PVRSP = os.environ.get('PVRSP', '/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17')

def records(cache=os.path.join(PVRSP, 'solver', 'alu.json')):
    if os.path.exists(cache): return json.load(open(cache))
    S, P = [], {}
    for sp, od in (('alu/spv/spec.json', 'alu/out'), ('alu/spv_sv/spec.json', 'alu/out_sv')):
        sp_path = os.path.join(PVRSP, sp)
        if not os.path.exists(sp_path): continue
        for entry in json.load(open(sp_path)):
            if od != 'alu/out' and entry.get('name') == 'base': continue
            S.append(entry)
        for f in sorted(glob.glob(os.path.join(PVRSP, od, '*.bin'))):
            nm = os.path.basename(f)[:-4]
            if od != 'alu/out' and nm == 'base': continue
            c, w = L.program(f)
            if c: P[nm] = (c, w)
    base = {(len(x), x[0] & 0xff) for x in L.groups(P['base'][0])}
    R = []
    for h in range(4):
        for tr in (True, False):
            for fam in dict.fromkeys(s['fam'] for s in S):
                if fam in ('base', 'mov', 'dup'): continue
                for name, ops, q in A.samples(P, S, fam, h, tr):
                    ops = [x for x in ops if (len(x), x[0] & 0xff) not in base]   # shapes the baseline also has
                    if not ops: continue
                    g = ops[-1]
                    R.append(dict(name=name, fam=fam, h=h, key='%s/%dw' % (fam, len(g)),
                                  nbits=32 * len(g), vars=q, bits=L.gint(g)))
    os.makedirs(os.path.dirname(cache), exist_ok=True); json.dump(R, open(cache, 'w'))
    return R
