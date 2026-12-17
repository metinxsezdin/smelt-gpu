#!/usr/bin/env python3
"""rawtex inputs (tri.cmd, tri_va.bin) from a fulllog capture with a .map.ta3d dump (k03L: linear 32x32 target,
varying-uv textured draw). Vendor data: write OUT into the scratchpad, never the repository.

usage: mkk03.py DIR NAME OUT [FILLDIR]
       mkk03.py --va VA_TA3D LOG OUT   (preferred: a vadump2 dump of the same job is complete; commands from LOG,
                                       every CPU-visible 6.16/6.33 range of LOG must be in the dump, else refused)
FILLDIR: a rawtri/rawtex input (tri_va.bin) whose records at the same VA and size stand in for CPU-visible buffers in
neither dump (the driver's own pages 0x8000000000, 0xe000000000, ...; k03L had them unmapped at both dumps).
tri.cmd: first 130.13/130.10 packets of NAME.log (as mkrawtex cmd_from_log); 3D +0xf8 must already be the linear form.
tri_va.bin: every CPU-mapped PMR of NAME.map.ta3d at its GPU VA (6.16, or 6.33 into the texture-state reservation:
flag bit 63 set, as vadump2 marks 6.33 pages), flags = the 6.8 allocation flags of that PMR.
"""
import os, struct, sys
sys.path.insert(0, os.path.dirname(__file__))
from mkrawtex import cmd_from_log, CMD3D

def main(d, name, out, fill=None):
    log = open(os.path.join(d, name + '.log')).read().splitlines()
    u64 = lambda b, o: struct.unpack_from('<Q', b, o)[0]
    flags, va_of, ts, res = {}, {}, set(), None
    for l in log:
        t = l.split()
        if 'BR' not in t: continue
        call = t[t.index('BR') + 1]; f = {x.split('=')[0]: x.split('=', 1)[1] for x in t if '=' in x}
        i = bytes.fromhex(f.get('IN', '')); o = bytes.fromhex(f.get('OUT', ''))
        if call == '6.8' and len(o) >= 16: flags.setdefault(u64(o, 8), u64(i, 0))
        elif call == '6.16': va_of.setdefault(u64(i, 32), u64(i, 0))
        elif call == '6.31': res = u64(i, 0)
        elif call == '6.33' and res is not None:
            pmr = u64(i, 8); page = struct.unpack_from('<I', i, 32)[0]
            va_of.setdefault(pmr, res + 0x1000 * page); ts.add(pmr)
    def maps_of(ta3d):
        sel, cur, m = {}, None, None
        for l in log:
            if l.startswith('SUBMIT_DUMP'):
                if cur is not None and cur == ta3d: sel = m
                cur = l.strip() == 'SUBMIT_DUMP_TA3D'; m = {}; continue
            t = l.split()
            if cur is not None and t and t[0] == 'MAPS' and 'renderD' in l: m[int(t[1].split('-')[0], 16)] = int(t[3], 16)
        if cur is not None and cur == ta3d: sel = m
        return sel
    recs, seen, missing = [], set(), []
    # the dump at the 130.10 kick first, then the earlier one (as smelt-cmd Snapshot::load_capture): buffers the
    # vendor had unmapped by the kick come from the earlier dump
    for dname, ta3d in ((name + '.map.ta3d', True), (name + '.map', False)):
        maps = maps_of(ta3d); dump = open(os.path.join(d, dname), 'rb').read(); at = 0
        while at + 16 <= len(dump):
            cpu, n = struct.unpack_from('<QQ', dump, at); at += 16; data = dump[at:at + n]; at += n
            off = maps.get(cpu)
            if off is None: continue
            pmr = off >> 12
            if pmr not in va_of or pmr in seen: continue
            seen.add(pmr); fl = flags.get(pmr, 0x333) | (1 << 63 if pmr in ts else 0)
            recs.append((va_of[pmr], data, fl, dname))
    for pmr, va in sorted(va_of.items(), key=lambda x: x[1]):
        if pmr not in seen and flags.get(pmr, 0) & 0x30 == 0x30:
            got = None
            if fill:
                F = open(os.path.join(fill, 'tri_va.bin'), 'rb').read(); o = 0
                while o < len(F):
                    fva, fn, ffl = struct.unpack_from('<QQQ', F, o); o += 24
                    if fva == va: got = F[o:o + fn]
                    o += fn
            print('not in either dump: %#x (pmr %#x, flags %#x)%s' % (va, pmr, flags[pmr], ' -> from %s, %#x bytes' % (fill, len(got)) if got else ''))
            if got: recs.append((va, got, flags[pmr], 'fill'))
            else: missing.append(va)
    if missing: sys.exit('REFUSED: CPU-visible vendor buffers in neither dump and not in FILLDIR: ' + ' '.join('%#x' % v for v in missing))
    c = cmd_from_log(os.path.join(d, name + '.log'))
    if struct.unpack_from('<I', c, CMD3D + 0xf8)[0] not in (0x001a2100, 0x00182900): sys.exit("3D +0xf8 is not a linear-target form (RGBA8 0x1a2100, BGRA8 0x182900)")
    os.makedirs(out, exist_ok=True); open(os.path.join(out, 'tri.cmd'), 'wb').write(c)
    with open(os.path.join(out, 'tri_va.bin'), 'wb') as o:
        for va, data, fl, _ in sorted(recs, key=lambda r: r[0]):
            data = data + bytes(-len(data) % 4096); o.write(struct.pack('<QQQ', va, len(data), fl)); o.write(data)
    print('wrote %s: %d records, ts pages %d' % (out, len(recs), sum(1 for r in recs if r[2] >> 63)))

def from_va(vat, logp, out):
    log = open(logp).read().splitlines(); u64 = lambda b, o: struct.unpack_from('<Q', b, o)[0]
    flags, want, res = {}, [], None
    for l in log:
        t = l.split()
        if 'BR' not in t: continue
        call = t[t.index('BR') + 1]; f = {x.split('=')[0]: x.split('=', 1)[1] for x in t if '=' in x}
        if call == '130.10': break  # only what exists at the draw's kick (later: the copy job's buffers)
        i = bytes.fromhex(f.get('IN', '')); o = bytes.fromhex(f.get('OUT', ''))
        if call == '6.8' and len(o) >= 16: flags.setdefault(u64(o, 8), u64(i, 0))
        elif call == '6.16' and flags.get(u64(i, 32), 0) & 0x30 == 0x30: want.append((u64(i, 0), u64(i, 16)))
        elif call == '6.31': res = u64(i, 0)
        elif call == '6.33' and res is not None and flags.get(u64(i, 8), 0) & 0x30 == 0x30:
            want.append((res + 0x1000 * struct.unpack_from('<I', i, 32)[0], 0x1000 * struct.unpack_from('<I', i, 24)[0]))
    B = open(vat, 'rb').read(); o = 0; have = []
    while o < len(B):
        va, n, fl = struct.unpack_from('<QQQ', B, o); o += 24 + n; have.append((va, n))
    miss = [w for w in want if not any(v <= w[0] and w[0] + w[1] <= v + n for v, n in have)]
    if miss: sys.exit('REFUSED: CPU-visible vendor ranges not in the dump: ' + ' '.join('%#x+%#x' % m for m in miss))
    c = cmd_from_log(logp)
    if struct.unpack_from('<I', c, CMD3D + 0xf8)[0] not in (0x001a2100, 0x00182900): sys.exit('3D +0xf8 is not a linear-target form')
    os.makedirs(out, exist_ok=True); open(os.path.join(out, 'tri.cmd'), 'wb').write(c); open(os.path.join(out, 'tri_va.bin'), 'wb').write(B)
    print('wrote %s: %d records, all %d CPU-visible ranges of the log present' % (out, len(have), len(want)))

if __name__ == '__main__':
    if sys.argv[1] == '--va': from_va(*sys.argv[2:5])
    else: main(*sys.argv[1:5])
