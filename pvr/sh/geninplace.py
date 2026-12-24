#!/usr/bin/env python3
"""inplace: iOS's copy of the picture into colour 1 (4d2ac5) and its rounded shape over it (3f294e) as a picture: the table, and later the package.
usage: geninplace.py table OUTDIR     the table: before.bgra, between.bgra, draws.txt, blocks.bin, tables.bin, table.txt, model.npz (what this Mac expects; a judge of nothing but the inputs)
       geninplace.py vendor PKG       the vendor's part: PKG/push with the table, needs $PVRSP/capkeep
       geninplace.py bar PKG OWN      writes PKG/pred.txt, pred.sha256 and README.txt; OWN: our two jobs (jobs/live, jobs/ours: tri.cmd, tri_va.bin, before.bgra; ui_replay; COMMIT; PASS.txt)
       geninplace.py read PKG OWN     after part (1): judges it and puts the picture beside our jobs; after (2) and (3): judges those
One pass of 15 draws, each the same quad over the whole target, cut by its scissor:
  2 copies, left and right half, with different scales: colour 0 into colour 1;   1 textured quad: a new picture into colour 0;   12 shapes, one for each region of 260 x 435 pixels, with the new picture
  inside and colour 1 outside, each with a corner, bounds and scales of its own. So what the copies wrote comes back into colour 0, at twelve scales.
Colours: every pixel of both pictures has a colour of its own, alpha too. The Mac's model is numpy's f32, with halves rounded by way of f32 (matpic2); its coverage is not the GPU's to the last bit."""
import glob, hashlib, inspect, os, shutil, struct, subprocess, sys   # inspect first: the tools folder has a dis.py
import numpy as np
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path += [os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
W, H = 780, 1740; f, h = np.float32, np.float16
half = lambda x: x.astype(f).astype(h).astype(f)
COPIES = [((0, 0, 390, H), 1.0859375, 0.92138671875), ((390, 0, 390, H), 0.77, 1.31)]              # iOS's two factors on the left
BIG = 1e4
# (corner where y is larger, where x is), bounds x0 y0 x1 y1, scales: colour 0 (150), colour 1 (146), out (148), how far the place runs over the region (x, y), its middle
SHAPES = [
    ((1.0, 1.0), (-BIG, -BIG, BIG, BIG), (1.0859375, 1.0859375, 0.92138671875), (1.35, 1.35), (0, 0)),        # iOS's scales
    ((0.0, 0.0), (-BIG, -BIG, BIG, BIG), (1.0859375, 1.0859375, 0.92138671875), (1.35, 1.35), (0, 0)),
    ((0.5, 0.25), (-BIG, -BIG, BIG, BIG), (1.0, 1.03, 1.0), (1.2, 2.0), (0.1, -0.3)),
    ((1.0, 0.0), (0.0, -BIG, BIG, BIG), (1.0, 1.9, 0.5), (1.5, 1.5), (0.3, 0.2)),                             # flat to the left
    ((0.0, 1.0), (0.0, 0.0, 2.0, 2.0), (1.21, 0.97, 1.07), (1.3, 1.3), (0.5, 0.5)),                           # one corner
    ((0.75, 0.75), (-0.8, -BIG, 0.8, BIG), (0.9, 1.11, 0.93), (1.6, 1.25), (0, 0.4)),
    ((0.3, 0.9), (-BIG, 0.0, BIG, 1.5), (2.0, 2.03, 0.499), (1.25, 1.6), (-0.4, 0.4)),
    ((1.0, 1.0), (-BIG, -BIG, BIG, BIG), (1.0, 0.61, 1.6), (40.0, 40.0), (0, 0)),                             # a small one, its edge within a pixel or two
    ((0.0, 0.0), (-BIG, -BIG, BIG, BIG), (1.0, 1.27, 0.79), (1.02, 1.02), (0, 0)),                            # nearly all inside
    ((0.6, 0.4), (-BIG, -BIG, BIG, BIG), (1.0, 3.7, 0.27), (3.0, 3.0), (1.5, -1.5)),
    ((1.0, 0.5), (-0.3, -0.3, BIG, BIG), (0.83, 0.881, 1.13), (1.4, 2.4), (0.2, 0.6)),
    ((0.2, 0.2), (0.0, 0.0, 0.0, BIG), (1.0, 1.043, 0.96), (2.0, 1.3), (0, 0)),                               # x held at 0: the smaller over the larger distance is 0, and 0 over 0 at one line
]
region = lambda k: (260 * (k % 3), 435 * (k // 3), 260, 435)
bits = lambda x: struct.unpack('<I', struct.pack('<f', x))[0]
fl = lambda x: struct.unpack('<f', struct.pack('<f', x))[0]


def block(corner=(0, 0), bounds=(0, 0, 0, 0), first=1.0, colour1=1.0, out=1.0, colour0=1.0):
    """272 bytes of buffer 1, as iOS lays them out; what the two functions do not read is filled with numbers that would show, but for the flags' byte, 153, which is 0"""
    b = bytearray(struct.pack('<136e', *[7.0 + k / 16 for k in range(136)])); b[152:156] = bytes((0xfc, 0, 0xff, 0xff))
    struct.pack_into('<2f', b, 0, *corner); struct.pack_into('<4e', b, 144, first, colour1, out, colour0); struct.pack_into('<4f', b, 192, *bounds); return bytes(b)


def draws():
    """(kind, scissor, uv at the top left and the bottom right corner of the target, block)"""
    L = [('copy', cut, (0.0, 0.0, 1.0, 1.0), block(first=s, out=t)) for cut, s, t in COPIES] + [('quad', (0, 0, W, H), (0.0, 0.0, 1.0, 1.0), block())]
    for k, (corner, bounds, (c0, c1, out), (rx, ry), (mx, my)) in enumerate(SHAPES):
        x, y, w, hh = region(k); u = lambda p: mx - rx + 2 * rx * (p - x) / w; v = lambda p: my - ry + 2 * ry * (p - y) / hh
        L.append(('shape', region(k), tuple(fl(q) for q in (u(0), v(0), u(W), v(H))), block(corner, bounds, 1.0, c1, out, c0)))
    return L


def coverage(uv, corner, bounds):
    """iOS's formula, in f32"""
    n = lambda x: np.frombuffer(struct.pack('<I', x), f)[0]; yy, xx = np.meshgrid(np.arange(H), np.arange(W), indexing='ij'); at = lambda a, b, p, m: f(a) + (f(b) - f(a)) * ((p.astype(f) + f(.5)) / f(m))
    a = [np.abs(np.clip(at(uv[i], uv[i + 2], p, m), f(bounds[i]), f(bounds[i + 2]))) for i, p, m in ((0, xx, W), (1, yy, H))]; l = np.sqrt(a[0] * a[0] + a[1] * a[1]); hi, lo = np.maximum(*a), np.minimum(*a)
    with np.errstate(all='ignore'): q = np.where(hi == 0, f(0), np.clip(lo / hi, f(0), f(1)))
    p = (n(0x4049fc11) - q * n(0x3f6d11e0)) * q; p = (p + n(0xc06909c0)) * q; p = (p + n(0x3fa24ecf)) * q; p = q * q * (p + n(0x3e897ce5)); far = (l + f(1)) - f(1) / (f(1) - p)
    c = [np.maximum(f(0), z * n(0x3fc3ab4b) + n(0xbf075697)) for z in a]; near = np.sqrt(c[0] * c[0] + c[1] * c[1]) * n(0x3f277765) + n(0x3eb11136)
    d = far + (near - far) * np.where(a[1] > a[0], f(corner[0]), f(corner[1])) - f(1); e = d + f(1); dx, dy = np.zeros_like(e), np.zeros_like(e)
    dx[:, ::2] = dx[:, 1::2] = e[:, 1::2] - e[:, ::2]; dy[::2] = dy[1::2] = e[1::2] - e[::2]; return np.clip(f(.5) - d / np.maximum(np.abs(dx) + np.abs(dy), n(0x38d1b717)), f(0), f(1)).astype(f)


def picture(before, between, L, copies=None, below=None):
    """colour 0 at the end; copies: the two copies' scales; below: what the shapes find in colour 1 instead"""
    C = COPIES if copies is None else copies; c0 = before[..., [2, 1, 0, 3]].astype(f) / f(255); c1 = np.zeros_like(c0)
    for (x, y, w, hh), s, t in C: r = np.s_[y:y + hh, x:x + w]; c1[r][..., :3] = half(half(c0[r][..., :3] * f(h(s))) * f(h(t))); c1[r][..., 3] = half(c0[r][..., 3])
    c0 = between[..., [2, 1, 0, 3]].astype(f) / f(255); c1 = c0 if below == 'colour 0' else c1 if below is None else below(c1); o = c0.copy(); G = np.zeros((H, W), f)
    for (kind, (x, y, w, hh), uv, _), (corner, bounds, (k0, k1, out), _, _) in zip(L[3:], SHAPES):
        r = np.s_[y:y + hh, x:x + w]; g = COVER.setdefault((uv, corner, bounds), None) if False else cover(uv, corner, bounds)[r]; G[r] = g; g = g[..., None]
        a = c0[r].copy(); a[..., :3] = a[..., :3] * f(h(k0)); b = c1[r].copy(); b[..., :3] = half(b[..., :3] * f(h(k1))); z = b + (a - b) * g; o[r][..., :3] = half(z[..., :3] * f(h(out))); o[r][..., 3] = half(z[..., 3])
    return (np.clip(o, 0, 1) * f(255) + f(.5)).astype(np.uint8)[..., [2, 1, 0, 3]], G


COVER = {}
def cover(uv, corner, bounds):
    k = (uv, corner, bounds)
    if k not in COVER: COVER[k] = coverage(*k)
    return COVER[k]


def table(d):
    os.makedirs(d, exist_ok=True); rnd = np.random.RandomState(20261224); L = draws(); pic = []
    for _ in range(2):
        p = rnd.randint(0, 256, (H, W, 4)).astype(np.uint8); m = rnd.randint(0, 8, (H, W))
        p[..., 3] = np.where(m == 0, 255, np.where(m == 1, 0, p[..., 3])); pic.append(p)
    before, between = pic; want, G = picture(before, between, L); diff = lambda p: int((p != want).any(-1).sum()); say = []
    say.append('%d pixels: outside the shapes (coverage 0) %d, on an edge %d, inside (1) %d; by region: %s' % (W * H, (G == 0).sum(), ((G > 0) & (G < 1)).sum(), (G == 1).sum(),
               ' '.join('%d/%d/%d' % tuple(int(q(G[y:y + b, x:x + a]).sum()) for q in (lambda g: g == 0, lambda g: (g > 0) & (g < 1), lambda g: g == 1)) for x, y, a, b in map(region, range(12)))))
    say.append('pixels that would be another colour if: the two copies were exchanged %d; the shapes read colour 0 where they read colour 1 %d; colour 1 were 0 %d; the new picture had come before the copies %d'
               % (diff(picture(before, between, L, [(COPIES[0][0], *COPIES[1][1:]), (COPIES[1][0], *COPIES[0][1:])])[0]), diff(picture(before, between, L, below='colour 0')[0]), diff(picture(before, between, L, below=np.zeros_like)[0]), diff(picture(between, between, L)[0])))
    step = lambda k: lambda c: np.concatenate([(c[..., :3].astype(h).view(np.uint16) + np.where(c[..., :3] > 0, k, 0).astype(np.int16)).astype(np.uint16).view(h).astype(f), c[..., 3:]], -1)
    say.append('and if every colour of colour 1 were one step of a half larger %d, smaller %d; if the copies rounded once, not twice %d' % (diff(picture(before, between, L, below=step(1))[0]), diff(picture(before, between, L, below=step(-1))[0]), diff(once(before, between, L))))
    say.append('colours in the two pictures: %d and %d; alpha 0: %d and %d, 255: %d and %d; pixels whose result is the picture in between: %d' % (*(len(np.unique(p.view(np.uint32))) for p in pic), *((p[..., 3] == v).sum() for v in (0, 255) for p in pic), int((want == between).all(-1).sum())))
    # iOS's two gamma tables, 32,768 halves each: 10.0 everywhere, so that a program that reads them though the flag is 0 paints white
    files = {'tables.bin': struct.pack('<e', 10.0) * 65536, 'before.bgra': before.tobytes(), 'between.bgra': between.tobytes(), 'blocks.bin': b''.join(b.ljust(512, b'\0') for _, _, _, b in L), 'table.txt': ('\n'.join(say) + '\n').encode(),
             'draws.txt': ''.join('%s %d %d %d %d %08x %08x %08x %08x %d\n' % (k, *cut, *map(bits, uv), i) for i, (k, cut, uv, _) in enumerate(L)).encode()}
    for n, b in files.items(): open(os.path.join(d, n), 'wb').write(b)
    np.savez_compressed(os.path.join(d, 'model.npz'), want=want, coverage=G); open(os.path.join(d, 'SHA256SUMS'), 'w').write(''.join('%s  %s\n' % (hashlib.sha256(b).hexdigest(), n) for n, b in sorted(files.items()))); print('\n'.join(say))


def once(before, between, L):
    """the copies with one rounding, as capcopy's forms and capfull's have it"""
    global half
    keep = half; n = [0]
    def one(x): n[0] += 1; return x if n[0] in (1, 4) else keep(x)                               # the first product of each copy
    half = one
    try: return picture(before, between, L)[0]
    finally: half = keep


sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()
get = lambda p: open(p, 'rb').read() if os.path.exists(p) else None


def captured(n):
    """the words the vendor made of our own shader, from capkeep: this Mac alone has them"""
    import frag_fields as FF
    B = FF.load_dump(os.environ['PVRSP'] + '/capkeep/out/%s.va.ta3d' % n); at = FF.usc(FF.words(B, 0xda0001d780, 2)[0]); w = next(w for w in (FF.words(B, at, k) for k in range(512, 0, -8)) if w)
    w = w[:w.index(0x8000031c) + 1]; return struct.pack('<%dI' % len(w), *w)


def vendor(d):
    d = os.path.abspath(d); t = d + '/push/table'
    if os.path.isdir(d + '/out') and os.listdir(d + '/out'): raise SystemExit(d + '/out exists: already run')
    shutil.rmtree(d, ignore_errors=True); os.makedirs(t); table(t); shutil.move(t + '/model.npz', d + '/model.npz'); k = os.environ['PVRSP'] + '/capkeep/push/'; ndk = os.path.expanduser('~/Android/sdk/ndk/29.0.14206865')
    for a, b in (('cp_k1', 'copy'), ('rr_k1', 'shape')): shutil.copy2(k + 'tex/%s/tri.frag.spv' % a, t + '/%s.frag.spv' % b)
    gl, cc = glob.glob(ndk + '/shader-tools/*/glslc')[0], glob.glob(ndk + '/toolchains/llvm/prebuilt/*/bin/aarch64-linux-android33-clang')[0]; W_ = ['-Wall', '-Wextra', '-Werror', '-Wno-missing-field-initializers', '-Wno-unused-parameter']
    for e in ('vert', 'frag'): subprocess.run([gl, '--target-env=vulkan1.1', '-o', t + '/quad.%s.spv' % e, HERE + '/../inplacepic.' + e], check=True)
    # runcap.py's check wants these two names in every folder; nothing loads them
    for e in ('vert', 'frag'): shutil.copy2(t + '/quad.%s.spv' % e, t + '/tri.%s.spv' % e)
    subprocess.run([cc, '-O1', *W_, '-o', d + '/push/captri', HERE + '/../inplacepic.c', '-lvulkan'], check=True); subprocess.run([cc, '-O2', '-s', *W_, '-o', d + '/push/vadump_gfx.so', HERE + '/../tools/learn/vastop.c', '-shared', '-fPIC'], check=True)
    shutil.copy2(k + 'fulllog_gfx.so', d + '/push/'); open(d + '/jobs.txt', 'w').write("# inplace, part (1): one submit by the vendor's driver, see README.txt\nref va dir=table out=o/ref.bgra\n")


PRED = """Frozen before the run. What is asked: do OUR programs of iOS's copy of the picture into colour 1 (4d2ac5) and of its rounded shape over it (3f294e), compiler/src/inplacefrag.rs, draw what
iOS's OWN live programs draw?

THE PASS is the same in all three parts: 780x1740, colours BGRA8, RGBA16F, R32F as iOS has them, colour 0 loaded with one picture; two copies (left and right half, different scales), a quad with a new
picture, twelve shapes, one for each region of 260 x 435. Every draw is the same quad of six indices over the whole target, corners at exactly -1 and 1, cut by its scissor. Outside the shapes colour 1
comes back into colour 0, scaled in twelve ways. %(pass)s
Checked once more by the package's writer, with a reader of his own, not the maker's: both jobs hold the table's pictures, all 15 blocks and the tables whole. The draws' state names entry d2 for the copies
and d4 for the shapes in `live`, which start iOS's two programs; d3 and d6 in `ours`, which start ours; the entries of iOS's two in `ours` (d2, d5) are named by no draw. The shape's entry says "takes
derivatives", its iterators are those of capkeep's rr_k1, the copy has none, as cp_k1.

(1) THE VENDOR'S DRIVER, one submit, with our own shaders' captured forms (capkeep cp_k1, rr_k1). It is a REFERENCE only if: the fence came in time (RESULT PASS); the programs that were compiled are
    those of capkeep, all their words, in the dump taken before the submit; and where the model has no edge (coverage 0 or 1: %(flat)d pixels) the picture is the model's in at least 99.9 %% of them.
(2) iOS's LIVE PROGRAMS, out of the cache on this Mac, in OUR pass, our own submit, one. PASSED: ui_replay says EQUAL against (1), and on the Mac the picture is (1)'s byte for byte, all four channels.
    If it differs, that is a FINDING, not a failure of ours: then the captured forms are not iOS's functions, or the pass is not what we think. Nothing of ours is sent. (2) may become the reference
    only in a new freeze, after it can be said why.
(3) OUR TWO PROGRAMS in the same pass, our own submit, one, only after (2) passed. PASSED: EQUAL, and byte for byte the picture of (1) and of (2).
    In (2) and (3) DROPPED, "says nothing", a refusal, no picture and any exit but 0 count as not passed, not as "no result".
THE FIRST THAT DOES NOT PASS ENDS THE RUN; so does a late or bad fence, a hang, a reboot, a lost phone. Nothing is run a second time.

WHAT THREE TIMES PASSED SHOWS: for draws whose flags' byte (153 of buffer 1) is 0, our two programs draw what iOS's own draw, for these colours, scales, corners and bounds.
WHAT IT DOES NOT SHOW: a draw with a flag set (our programs are never used for one: each draw's byte is checked, and once more in the finished job); more than 8 bits of the copy's alpha, for no shape
scales it; colour 1 where nothing reads it, which iOS does not keep.
HOW SHARP IT IS (the model; table.txt): if the copies rounded once instead of twice, %(once)s pixels would be another colour; if every colour of colour 1 were one step of a half off, more than 100,000.
EXPECTED: (1) a reference, (2) passed, (3) passed. The model, for information: at least 99.9 %% of the pixels without an edge, and on the %(edge)d with one within 2 of 255 in at least 95 %%.
"""
README = """inplace and inplace-own: iOS's copy of the picture (4d2ac5, 2.68 %% of the fragment binds) and its rounded shape over it (3f294e, 1.71 %%) drawn as one picture, NOT run.
Written by pvr/sh/geninplace.py; the jobs of parts (2) and (3) by the maker in platform/src/uiown.rs (%(commit)s). The bar is pred.txt; read it first. This is NOT a package that only compiles.

THREE GPU SUBMITS, each in a process of its own, no retry:
  (1) one by the vendor's driver, plain Vulkan (pvr/inplacepic.c, as push/captri): job `ref`. It writes the driver's small buffers to a dump, uploads two pictures, draws 15 quads in one pass and copies
      the picture back. The fence has 2 s. A hang or a failed submit exits with 124, and runcap.py stops by itself.
  (2) one of OUR OWN submits, with iOS's two LIVE fragment programs in our pass: inplace-own/jobs/live.
  (3) one of OUR OWN submits, with OUR two fragment programs in the same pass: inplace-own/jobs/ours.
      Both through ui_replay --compare (sha256 %(replay)s..): ui_replay's own fence limit, 20 s for the process.
      The vertex program and the quad's program are the vendor's from iOS's pipelines. Both jobs passed the check that every job of ours passes before a kick, on the Mac.
  WHAT LIES WHERE THE TABLES ARE: iOS's gamma tables (buffer 7, 128 KiB) are bound and mapped in both jobs, though every draw's flag is 0: tables.bin, 10.0 in every entry, so that a program that read
  them would paint white, and none can read an address that is not there.
The live programs come from the shader cache on this Mac. They lie in jobs/live/tri_va.bin, and in
jobs/ours/tri_va.bin as well, unused there: neither inplace nor inplace-own ever goes into git, nor their words into notes or logs.
Needs in (1): dynamicRenderingLocalRead, dynamicRendering, shaderFloat16, uniform 16-bit storage, independentBlend (matpic2 had them), and uniform offsets of 512 or a part of it.

RUN (coordinator only: iOS off; PHONE-STOP moved aside and put back as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/inplace && shasum -a 256 -c pred.sha256) && (cd $PVRSP && grep -E '^[0-9a-f]{64}  ' inplace/pred.txt | shasum -a 256 -c | grep -v ': OK')    # the second must print nothing
  # (1), with the phone lock taken:
  python3 pvr/sh/runcap.py $PVRSP/inplace --phone /data/local/tmp/smeltinplace --stop-on-fail
  python3 pvr/sh/geninplace.py read $PVRSP/inplace $PVRSP/inplace-own     # must say REFERENCE, and then puts it beside our jobs; else stop here
  # (2) and (3), with the lock RELEASED: run_replay.sh takes it itself, and stops with 4 at a hang, a reboot or a lost phone. After any exit but 0 nothing more is run.
  export UI_REPLAY=$PVRSP/inplace-own/ui_replay
  for n in live ours; do pvr/sh/run_replay.sh $PVRSP/inplace-own/out/$n $PVRSP/inplace-own/jobs/$n --compare || break; done
  python3 pvr/sh/geninplace.py read $PVRSP/inplace $PVRSP/inplace-own     # the bar, for all three
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/inplace --list
"""


def bar(d, own):
    d, own = os.path.abspath(d), os.path.abspath(own); root = os.path.dirname(d); t = d + '/push/table'; G = np.load(d + '/model.npz')['coverage']; edge = int(((G > 0) & (G < 1)).sum())
    for j in ('live', 'ours'):
        if sha('%s/jobs/%s/before.bgra' % (own, j)) != sha(t + '/before.bgra'): raise SystemExit(j + ': the job has another earlier picture')
        if os.path.exists('%s/jobs/%s/vulkan.bgra' % (own, j)): raise SystemExit(j + ': a reference is there already')
    names = [d + '/jobs.txt', d + '/model.npz', root + '/ios3pm/pm4/tri.cmd', root + '/ios3pm/pm4/tri_va.bin'] + sorted(os.path.join(a, f) for x in (d + '/push', own) for a, _, l in os.walk(x) for f in l); T = open(t + '/table.txt').read()
    text = PRED % {'pass': open(own + '/PASS.txt').read().strip(), 'flat': W * H - edge, 'edge': edge, 'once': T.split('rounded once, not twice ')[1].split('\n')[0]} + '\nWHAT IS RUN:\n' + ''.join('%s  %s\n' % (sha(a), os.path.relpath(a, root)) for a in names) + '\nTHE TABLE:\n' + T
    open(d + '/pred.txt', 'w').write(text); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(d + '/pred.txt')); open(d + '/README.txt', 'w').write(README % dict(commit=open(own + '/COMMIT').read().strip(), replay=sha(own + '/ui_replay')[:16]))
    print(open(d + '/pred.sha256').read().strip())


def read(d, own):
    d, own = os.path.abspath(d), os.path.abspath(own)
    if open(d + '/pred.sha256').read().split()[0] != sha(d + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    g, log, dump = get(d + '/out/ref.bgra'), (get(d + '/out/ref.out') or b'').decode('utf-8', 'replace'), get(d + '/out/ref.va.ta3d')
    if not g or len(g) != W * H * 4: print('(1) the vendor: not run, or no picture'); return 1
    M = np.load(d + '/model.npz'); G = M['coverage']; a = np.frombuffer(g, np.uint8).reshape(H, W, 4); flat = (G == 0) | (G == 1); right = (a == M['want']).all(-1); off = np.abs(a.astype(int) - M['want'].astype(int)).max(-1)
    came, words = 'RESULT PASS' in log, [bool(dump) and captured(n) in dump for n in ('cp_k1', 'rr_k1')]; share = right[flat].mean(); ok = came and all(words) and share >= .999
    print("(1) the vendor: %s: fence %s, programs are capkeep's %s, the model's pixel in %.4f %% of the %d without an edge" % ('REFERENCE' if ok else 'NO REFERENCE', came, words, 100 * share, flat.sum()))
    print('    for information: outside %d wrong, inside %d; on an edge %d of %d are the model\'s, within 2 of 255 %d, at most %d off' % ((~right & (G == 0)).sum(), (~right & (G == 1)).sum(), right[~flat].sum(), (~flat).sum(), (off[~flat] <= 2).sum(), off[~flat].max()))
    if not ok: print('(2) and (3) must not run'); return 1
    for j in ('live', 'ours'):
        v = '%s/jobs/%s/vulkan.bgra' % (own, j)
        if get(v) != g: open(v, 'wb').write(g)
    for n, j, what in ((2, 'live', "iOS's live programs"), (3, 'ours', 'our programs')):
        o = '%s/out/%s' % (own, j); b = get(o + '/picture.bgra'); log = (get(o + '/log.txt') or b'').decode('utf-8', 'replace')
        if b is None and not log: print('(%d) %s: not run' % (n, what)); return 1
        ok = b == g and 'EQUAL' in log and 'DROPPED' not in log and 'SAYS NOTHING' not in log.upper(); print('(%d) %s: %s' % (n, what, 'PASSED' if ok else ('A FINDING: ' if n == 2 else 'FAILED: ') + ('no picture' if b is None else said(b, a, G))))
        if not ok:
            if n == 2: print('(3) must not run')
            return 1
    return 0


def said(b, a, G):
    if len(b) != W * H * 4: return 'a picture of %d bytes' % len(b)
    x = np.abs(np.frombuffer(b, np.uint8).reshape(H, W, 4).astype(int) - a.astype(int)); w = x.any(-1); by = [int(w[y:y + q, z:z + p].sum()) for z, y, p, q in map(region, range(12))]
    return '%d pixels differ, by at most %d: outside %d, edge %d, inside %d; alpha %d; by region %s' % (w.sum(), x.max(), (w & (G == 0)).sum(), (w & (G > 0) & (G < 1)).sum(), (w & (G == 1)).sum(), (x[..., 3] > 0).sum(), by)


if __name__ == '__main__':
    A = sys.argv[1:]; F = {('table', 2): table, ('vendor', 2): vendor, ('bar', 3): bar, ('read', 3): read}.get((A[0] if A else None, len(A)))
    if not F: raise SystemExit(__doc__)
    sys.exit(F(*A[1:]))
