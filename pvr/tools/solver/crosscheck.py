#!/usr/bin/env python3
"""Compare what the solver decodes automatically with fields decoded by hand (bit positions only, from
ISA-ALU-NOTES.md and texstate.py / TEXTURE-NOTES 12). Expected: hand fields with >= 3 values in the captures come
out 'decoded' at the same positions; fields seen at 1-2 values stay partial/unknown (correct under the >= 3 rule)."""
import sys, os
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run

# (record set, var, transform, value-bit positions) ; positions in the concatenated little-endian words
HAND = [('alu/int/64b', 'dst', 'id', [19, 41, 53, 59], 'ISA-ALU-NOTES dst'),
        ('alu/int/64b', 'lo', 'id', [15, 38, 37, 40], 'ISA-ALU-NOTES add a (a <= b)'),
        ('alu/int/64b', 'hi', 'id', [6, 16, 17, 36], 'ISA-ALU-NOTES add b'),
        ('tex/image', 'texw', 'add-1', [27, 28, 29, 30, 31, 32, 33], 'texstate (W-1)&31<<27, (W-1)>>5 in +4'),
        ('tex/image', 'texh', 'add-1', [42, 43, 44, 45, 46, 47], 'texstate (H-1)<<10 in +4'),
        ('tex/sampler', 'border', 'shr1', [64, 65], 'texstate +8 = border/2'),
        ('tex/sampler', 'minf', 'id', [42], 'texstate min<<10 (1 bit: cannot reach 3 values)'),
        ('tex/sampler', 'mipmode', 'id', [44], 'texstate mip<<12 (1 bit)'),
        ('tex/sampler', 'addru', 'table', [45, 46, 47], 'texstate U<<13 table {0,1,2,4}'),
        ('tex/sampler', 'addrv', 'table', [48, 49, 50], 'texstate V<<16 table')]

def main():
    res = run.main([]); print('\n== cross-check against hand-decoded fields')
    ok = 0
    for key, var, t, pos, src in HAND:
        r = res.get(key); fs = [f for f in (r['fields'] if r else []) if f['var'] == var]
        got = None
        for f in fs:
            bits = [b[0] if b and len(b) == 1 else b for b in f['bits']] if f['kind'] == 'slice' else f['bits']
            got = (f['status'], f.get('trans', f['kind']), bits)
            if f['status'] == 'decoded' and bits == pos and f.get('trans', 'table') == t: break
        same = got and got[0] == 'decoded' and got[2] == pos
        ok += bool(same)
        print(f"  {'SAME ' if same else 'NOT  '} {key:12} {var:8} hand {pos} ({src}); solver {got}")
    print(f"  {ok} of {len(HAND)} hand fields reproduced as decoded at the same positions")

if __name__ == '__main__': main()
