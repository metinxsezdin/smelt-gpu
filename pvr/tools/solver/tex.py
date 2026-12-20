"""Texture state records: image entry (8 words) and sampler entry (4 words) the texture unit reads, per capture.
Uses texstate.py loaders; descriptor pair at 0x8000020c00 (an operand). Vars = numeric CONFIG keys + rowPitch."""
import json, os, re, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..'))
import texstate as TS

PVRSP = os.environ.get('PVRSP', '/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17')
BATCHES = ['cap6/out', 'capst/out', 'captw/out', 'cap9/out', 'capfbc/out', 'capmix3/out', 'k03base/out', 'capsamp1/out', 'capa8/out', 'capsvtex/out']

def num(s):
    try: return int(s, 0)
    except ValueError: pass
    try:
        f = float(s); return {'': f}
    except ValueError: return None

def cfgvars(cfg, out):
    V = {}
    for k, s in cfg.items():
        x = num(s)
        if isinstance(x, int): V[k] = x
        elif isinstance(x, dict):                       # float: keep exact x2 / x256 scalings only
            f = x['']
            for m in (1, 2, 256):
                if float(int(f * m)) == f * m: V[f'{k}*{m}'] = int(f * m) & 0xffffffff
    for k in ('lodbias',):                               # float knobs: one key for every record (ints too), signed
        if k in cfg and float(cfg[k]) * 256 == int(float(cfg[k]) * 256): V[k + '*256'] = int(float(cfg[k]) * 256)
    if 'swz' in cfg: V['swz'] = sum(('rgba01'.index(c) if c in 'rgba01' else 7) << 3 * (3 - i) for i, c in enumerate(cfg['swz'][:4]))
    p = TS.texlayout(out)
    if p: V['rowPitch'] = p
    return V

def records(cache=os.path.join(PVRSP, 'solver', 'tex.json')):
    if os.path.exists(cache): return json.load(open(cache))
    R = []
    for b in BATCHES:
        d = os.path.join(PVRSP, b)
        if not os.path.isdir(d): continue
        for n in sorted(os.listdir(d)):
            if not n.endswith('.out') or not os.path.exists(os.path.join(d, n[:-4] + '.va.ta3d')): continue
            out = os.path.join(d, n); cfg = TS.config(out)
            if cfg.get('tex') != '1' or cfg.get('inatt') == '1' or 'minf' not in cfg: continue
            B = TS.load(os.path.join(d, n[:-4] + '.va.ta3d')); dp = TS.rd(B, 0x8000020c00, 2)
            if not dp: continue
            img = TS.rd(B, TS.TEXSTATE + 16 * dp[0], 8); smp = TS.rd(B, TS.TEXSTATE + 16 * dp[1], 4)
            if not img or not smp: continue
            V = cfgvars(cfg, out)
            R.append(dict(name=b.split('/')[0] + '/' + n[:-4], vars=V,
                          image=sum(w << 32 * i for i, w in enumerate(img)), sampler=sum(w << 32 * i for i, w in enumerate(smp))))
    os.makedirs(os.path.dirname(cache), exist_ok=True); json.dump(R, open(cache, 'w'))
    return R
