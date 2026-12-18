#!/usr/bin/env python3
"""Own rawtex input that draws with VENDOR-COMPILED programs (vcomp: metal2vulkan SPIR-V compiled by the vendor driver,
captrim2v m2v_fixed att=3, PASS 2026-12-18 02:21) inside the pm4 render pass (our pass words, PASS 00:38).

usage: mkvcown.py PM4DIR VCOMP_VA_TA3D OUT
  PM4DIR: tri.cmd + tri_va.bin of pm4 (commands unchanged: vcomp has no command log, so pm4's are the commands).
  Writes OUT/tri.cmd (= pm4's), OUT/tri_va.bin, OUT/words.txt (every word taken from vcomp / moved, with its reason).
Vendor data in the inputs and OUT: scratchpad only, never the repository.

Rules (all from gfxreach.py roots; the same driver gives both dumps the same heap layout):
  draw  = ranges reached from 'VDM ...', 'fragment ...', '0xed entry ...', 'state block ...' when gfxreach runs pm4's
          tri.cmd over the vcomp dump -> vcomp's bytes (vertex/shared/fragment/per-pixel USC + PDS, DOUTI block, VDM).
  pass  = everything else (background/clear, second background, end-of-render, contexts) -> pm4's bytes.
  Collisions in the PDS data page 0xda00020000 (measured, both dumps):
    vcomp: vertex +0x00, fragment +0x40, shared +0x70, end-of-render +0xa0, background +0xb0, second bg +0xc0
    pm4:   (draw)                         end-of-render +0x70, background +0x80, second bg +0x90  (tri.cmd 3D words fix these)
    -> vcomp's shared data moves to +0x100: VDM word 4 = PDS data offset from 0xda00000000 (gfxreach st[4];
       pm4 0x20040, vcomp 0x20070), set to 0x20100.
    -> pm4's background DOUT D sources (40-bit address lo/hi pairs at +0x80 / +0x90, same form in both dumps:
       pm4 0x80003971d0 / 0x80003971e0, vcomp 0x80003aa200 / 0x80003aa210) move with their 5 words into vcomp's
       0x80003aa200 / 0x80003aa210 (pm4's 0x8000397000 buffer overlaps vcomp's 0x800038a000 and is dropped).
  Buffers: vcomp's draw buffers at their own VAs (pm4's 0x8000377000 / 0x8000397000 / 0x8000370000 / 0x8000372000 dropped:
    only pm4's own draw reached them). da0001f080 = vcomp's 0x800038a000 (same role as pm4's 0x8000377000: same size,
    same flags, same non-zero count). Texture-state: vcomp's 0x200000 descriptor arrays trimmed to 0x20000 (rawtex
    takes <= 0x100000; gfxreach reaches only +0..+0x28 of each; the bytes cut are checked zero).
  Texture 0x8000385000 (2x2 RGBA8 optimal, 6.33 page, NOT in the dump): page synthesised, every word 0xff2060a0 (the
    captrim2v upload value; all texels equal, so the tiling order cannot matter; the output uses only alpha).
  Target, end-of-tile store (0xe00024a000), clear colour: pm4's (linear RGBA8 at 0x800036f000, 0xff400000).
"""
import os, re, struct, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
DRAW = re.compile(r'^(VDM |fragment |0xed entry |state block )')


def load(p):
    d = open(p, 'rb').read(); o = 0; r = []
    while o < len(d):
        va, ln, fl = struct.unpack_from('<QQQ', d, o); o += 24; r.append([va, bytearray(d[o:o + ln]), fl]); o += ln
    return r


def find(recs, a, n=4):
    for va, x, fl in recs:
        if va <= a and a + n <= va + len(x): return x, a - va
    raise SystemExit('not mapped 0x%x' % a)


def rd(recs, a):
    x, o = find(recs, a); return struct.unpack_from('<I', x, o)[0]


def main(pm4, vta, out):
    B = load(os.path.join(pm4, 'tri_va.bin')); V = load(vta); vd = {va: (x, fl) for va, x, fl in V}
    log = []
    def put(a, w, why):
        x, o = find(B, a); old = struct.unpack_from('<I', x, o)[0]; struct.pack_into('<I', x, o, w)
        log.append('%x %08x -> %08x %s' % (a, old, w, why))
    # 1. draw ranges (gfxreach, pm4 commands over the vcomp dump)
    g = subprocess.run([sys.executable, os.path.join(HERE, 'gfxreach.py'), os.path.join(pm4, 'tri.cmd'), vta, '--all'],
                       capture_output=True, text=True, check=True).stdout
    cur = None; ranges = []
    for l in g.splitlines():
        m = re.match(r'^\d+\s+0x([0-9a-f]+)\s', l)
        if m: cur = int(m.group(1), 16); continue
        m = re.match(r'^\s+\+0x([0-9a-f]+)\.\.\+0x([0-9a-f]+)\s+(\S+(?: \S+)?)\s{2,}(.*)$', l)
        if m and cur is not None and DRAW.match(m.group(4)): ranges.append((cur + int(m.group(1), 16), cur + int(m.group(2), 16), m.group(4)))
    heaps = (0xe000246000, 0xda0001a000, 0xed00000000, 0xeb00002000)
    for a0, a1, who in ranges:
        if not any(h <= a0 < h + 0x20000 for h in heaps): continue  # buffers: whole records below
        if 0xda00020000 <= a0 < 0xda00040000: continue                # PDS data page: below
        for a in range(a0 & ~3, a1, 4):
            w = rdv(vd, a)
            if rd(B, a) != w: put(a, w, 'vcomp draw: ' + who)
    # 2. PDS data page
    pv = vd[0xda00020000][0]; pb, _ = find(B, 0xda00020000)
    for o in range(0, 0x70, 4):
        w = struct.unpack_from('<I', pv, o)[0]
        if struct.unpack_from('<I', pb, o)[0] != w: put(0xda00020000 + o, w, 'vcomp vertex/fragment PDS data')
    for o in range(0xb0, 0x200, 4):
        if struct.unpack_from('<I', pb, o)[0]: raise SystemExit('pm4 PDS data not zero at +0x%x' % o)
    for i in range(12):
        put(0xda00020100 + 4 * i, struct.unpack_from('<I', pv, 0x70 + 4 * i)[0], 'vcomp shared PDS data moved +0x70 -> +0x100')
    assert rd(B, 0xda00020080) == 0x003971d0 and rd(B, 0xda00020090) == 0x003971e0, 'pm4 background sources'
    clr = [rd(B, 0x80003971d0 + 4 * i) for i in range(4)]; dma2 = rd(B, 0x80003971e0)
    put(0xda00020080, 0x003aa200, 'pm4 background DOUT D source moved 0x80003971d0 -> 0x80003aa200')
    put(0xda00020090, 0x003aa210, 'pm4 second background DOUT D source moved 0x80003971e0 -> 0x80003aa210')
    # 3. VDM stream
    for o in range(0, 0x88, 4):
        w = struct.unpack_from('<I', vd[0xeb00002000][0], o)[0]
        if rd(B, 0xeb00002000 + o) != w: put(0xeb00002000 + o, w, 'vcomp VDM stream')
    assert rd(B, 0xeb00002010) == 0x00020070
    put(0xeb00002010, 0x00020100, 'VDM w4 shared PDS data offset (moved)')
    # 4. buffers
    # rawtex takes <= 40 records. Dropped: pm4 draw buffers (reached only by pm4's draw), pm4's unreached 6.33 pages
    # (0x8000371000/374000/375000, 0x800036b000 all zero), and vcomp buffers that gfxreach does not reach and no word of
    # the dump points to (address or BDA-0x80000000 form): 0x800037b000, 0x8000380000, 0x8000382000, 0x8000383000,
    # 0x8000384000, 0xec00000000, 0xf040841000, 0xf040861000 (vcomp's own background image state, unused here).
    drop = {0x8000370000, 0x8000372000, 0x8000377000, 0x8000397000, 0x8000371000, 0x8000374000, 0x8000375000, 0x800036b000}
    B = [r for r in B if r[0] not in drop]
    skip = {0x800037b000, 0x8000380000, 0x8000382000, 0x8000383000, 0x8000384000, 0xf040841000, 0xf040861000}
    take = [va for va, x, fl in V if (0x8000378000 <= va < 0x8000400000 or 0xf040211000 <= va < 0xf040900000) and va not in skip]
    for va in take:
        x, fl = vd[va]; x = bytearray(x)
        if va >= 0xf040000000 and len(x) > 0x20000:
            assert not any(x[0x20000:]), 'non-zero past 0x20000 in %x' % va; x = x[:0x20000]
            log.append('%x record trimmed 0x%x -> 0x20000 (rest zero)' % (va, len(vd[va][0])))
        B.append([va, x, fl]); log.append('%x record from vcomp (0x%x bytes, flags 0x%x)' % (va, len(x), fl))
    # 0x80003aa000: pm4's tri.cmd 3D +0x1e4 puts the partial-render SPM at 0x80003b8000 (0x4000) inside vcomp's 0x20000
    # record; gfxreach reaches only +0..+0x214 of it, so it is trimmed to 0x1000 (rest checked zero).
    for r in B:
        if r[0] == 0x80003aa000:
            assert not any(r[1][0x1000:]); r[1] = r[1][:0x1000]; log.append('80003aa000 record trimmed 0x20000 -> 0x1000 (rest zero; SPM 0x80003b8000)')
    # f040411000/421000/431000: three contiguous 0x10000 descriptor arrays, same flags -> one 0x30000 record (40 limit)
    m = [r for r in B if r[0] in (0xf040411000, 0xf040421000, 0xf040431000)]
    assert len(m) == 3 and len({r[2] for r in m}) == 1 and all(len(r[1]) == 0x10000 for r in m)
    B = [r for r in B if r not in m] + [[0xf040411000, m[0][1] + m[1][1] + m[2][1], m[0][2]]]
    log.append('f040411000 record = vcomp f040411000+421000+431000 joined (0x30000)')
    # f040011000: vcomp's descriptor array start (texture image state, reached), trimmed to pm4's size
    x, fl = vd[0xf040011000]; assert not any(x[0x20000:])
    for r in B:
        if r[0] == 0xf040011000: r[1] = bytearray(x[:0x20000]); log.append('f040011000 record = vcomp first 0x20000 (rest zero)')
    for va in (0xf000010000, 0xf04000f000):  # image / sampler entries of the vcomp fragment
        for r in B:
            if r[0] == va: r[1] = bytearray(vd[va][0]); log.append('%x page from vcomp (image/sampler entry)' % va)
    tex = bytearray(struct.pack('<I', 0xff2060a0) * 0x400)
    B.append([0x8000385000, tex, 0xa900000000000033]); log.append('8000385000 record synthesised: 0x400 x ff2060a0 (2x2 texture, not dumped)')
    # pm4 background words into vcomp's background slot
    for i, w in enumerate(clr): put(0x80003aa200 + 4 * i, w, 'pm4 clear words (were 0x80003971d0)')
    put(0x80003aa210, dma2, 'pm4 second DMA word (was 0x80003971e0)')
    put(0xda0001f080, rdv(vd, 0xda0001f080), 'vcomp 0x800038a000 (pm4 0x8000377000 role)')
    # v2 (after the vcown 02:57 run: TA 61 ms, nothing drawn): TA +0x18 (tri.cmd +0x188) state record at 0x8000020e00
    # points (w0 << 3, w2|w3.lo) into pm4's dropped 0x8000397000 (0x80003971b0 / c0); in vcown that VA lies inside
    # vcomp's 0x800038a000 record and is zero. vcomp's own record (0x8000020d80) points at 0x80003aa1e0 / 1f0, whose
    # bytes equal pm4's 0x80003971b0.. (checked here). Repoint pm4's record there.
    rec = struct.unpack_from('<Q', open(os.path.join(pm4, 'tri.cmd'), 'rb').read(), 0x188)[0] & 0xffffffffff
    assert rec == 0x8000020e00, hex(rec)
    vr = [rdv(vd, 0x8000020d80 + 4 * i) for i in range(4)]; pr = [rd(B, rec + 4 * i) for i in range(4)]
    assert vr[1] == pr[1] and vr[3] == pr[3] and pr[0] << 3 == 0x3971b0 and vr[0] << 3 == 0x3aa1e0, (vr, pr)
    assert bytes(find(B, 0x80003aa1e0, 0x20)[0][0x1e0:0x200]) == bytes(find(load(os.path.join(pm4, 'tri_va.bin')), 0x80003971b0, 0x20)[0][0x1b0:0x1d0])
    put(rec, vr[0], 'TA +0x18 state record w0 -> 0x80003aa1e0 (was pm4 0x80003971b0, dropped buffer)')
    put(rec + 8, vr[2], 'TA +0x18 state record w2 -> 0x80003aa1f0 (was pm4 0x80003971c0)')
    B.sort(key=lambda r: r[0])
    for (a, x, _), (b, _, _) in zip(B, B[1:]):
        assert a + len(x) <= b, 'overlap %x %x' % (a, b)
    assert len(B) <= 40, '%d records > rawtex 40' % len(B)
    os.makedirs(out)
    open(os.path.join(out, 'tri.cmd'), 'wb').write(open(os.path.join(pm4, 'tri.cmd'), 'rb').read())
    with open(os.path.join(out, 'tri_va.bin'), 'wb') as f:
        for va, x, fl in B: f.write(struct.pack('<QQQ', va, len(x), fl)); f.write(x)
    open(os.path.join(out, 'words.txt'), 'w').write('\n'.join(log) + '\n')
    print('%d records, %d log lines' % (len(B), len(log)))
    # pass check (missed in v1): every range gfxreach reaches in OUT from a non-draw root must hold pm4's bytes,
    # unless the word was put() on purpose. pm4 ranges inside dropped buffers then fail here.
    P = load(os.path.join(pm4, 'tri_va.bin')); moved = {int(l.split()[0], 16) for l in log if re.match(r'^[0-9a-f]+ [0-9a-f]{8} ->', l)}
    moved |= set(range(0x80003aa1e0, 0x80003aa200, 4))  # repointed record target: equal to pm4's 0x80003971b0.. (asserted)
    g = subprocess.run([sys.executable, os.path.join(HERE, 'gfxreach.py'), os.path.join(out, 'tri.cmd'), os.path.join(out, 'tri_va.bin'), '--all'],
                       capture_output=True, text=True, check=True).stdout.split('== readback')[0]
    bad = 0; cur = None
    for l in g.splitlines():
        m = re.match(r'^\d+\s+0x([0-9a-f]+)\s', l)
        if m: cur = int(m.group(1), 16); continue
        m = re.match(r'^\s+\+0x([0-9a-f]+)\.\.\+0x([0-9a-f]+)\s+(\S+(?: \S+)?)\s{2,}(.*)$', l)
        if not m or cur is None or DRAW.match(m.group(4)): continue
        for a in range(cur + int(m.group(1), 16), cur + int(m.group(2), 16), 4):
            if a in moved or not 0x8000000000 <= a < 0x8000400000: continue
            try: pw = rd(P, a)
            except SystemExit: pw = None
            if pw is not None and rd(B, a) != pw:
                bad += 1; print('PASS-CHECK %x out %08x pm4 %08x (%s)' % (a, rd(B, a), pw, m.group(4)))
    print('pass check: %d words differ from pm4' % bad)
    if bad: sys.exit(1)


def rdv(vd, a):
    for va, (x, fl) in vd.items():
        if va <= a < va + len(x): return struct.unpack_from('<I', x, a - va)[0]
    raise SystemExit('vcomp not mapped 0x%x' % a)


if __name__ == '__main__':
    if len(sys.argv) != 4: sys.exit(__doc__)
    main(*sys.argv[1:])
