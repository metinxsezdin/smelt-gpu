#!/usr/bin/env python3
"""Capture package capvin: what the vertex programs of iOS's path rect and path cubic still need (VERTEX-NOTES, last section). Own GLSL, compile only, nothing is submitted.
usage: gencapvin.py OUTDIR            writes the package (needs GLSLC, NDK; as learn.py)
       gencapvin.py read OUTDIR [-v]  scores the frozen predictions on OUTDIR/out and prints the open ones' words
 fr_S_W      one binding by instances: W words of a record of S bytes            (path rect: S = 20, W = 5)
 fo_S_O_W    the same from byte O of the record; fa_*: a record's attributes in another cut or order
 fd_S_W_D    one step every D instances                                          (path cubic: S = 40, D = 8)
 ft_D        two bindings: two floats per instance, and a record of 40 bytes every D instances   (path cubic without the instance number)
 id_*        the instance number, alone, beside fetches, with the vertex number, with a first instance
 rc_*        a reciprocal by source and result register; bo_*: one operation on bits by constant and register
 pr_*, pc_*  a whole path rect and path cubic of our own, the second by each of the two ways"""
import hashlib, json, os, shutil, struct, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
ARGS = 'vb=1 vcomp=4 vm=1 ubo=2'
TY = {1: 'float', 2: 'vec2', 3: 'vec3', 4: 'vec4', 'h': 'vec4'}
SIZE = {1: 1, 2: 2, 3: 3, 4: 4, 'h': 2}
HEAD = ('#version 450\nlayout(location = 0) in vec4 pos;\nlayout(set = 0, binding = 3) uniform U { mat4 m; vec4 so; vec4 b; } u;\n'
        'layout(set = 0, binding = 4) uniform U2 { vec4 a; vec4 b; vec4 c; vec4 d; } u2;\n')
OUT = []


def job(name, body, outs, recs=(), inst=2, first=0, pred=None, why='', args=''):
    """recs: [(stride, step, [(format, offset), ..])]; their attributes are r1, r2, .. in order; outs: [(name, components)]"""
    n, decl, spec = 0, '', []
    for s, d, at in recs:
        l = []
        for f, o in at: n += 1; decl += 'layout(location = %d) in %s r%d;\n' % (n, TY[f], n); l.append('%d.%s@%d' % (n, f, o))
        spec.append('/%dx%d:%s' % (s, d, ','.join(l)))
    rec = ' rec=%d%s%s' % (inst, ',%d' % first if first else '', ''.join(spec)) if recs else ''
    v = ''.join('layout(location = %d) noperspective out %s %s;\n' % (k, TY[c], o) for k, (o, c) in enumerate(outs))
    frag = '#version 450\n' + v.replace(' out ', ' in ') + 'layout(location = 0) out vec4 o;\nvoid main() { o = %s; }\n' % ' + '.join({1: 'vec4(%s)', 2: '%s.xyxy', 3: '%s.xyzx', 4: '%s'}[c] % o for o, c in outs)
    OUT.append(dict(name=name, kind='p', fam=name.split('_')[0], vert=HEAD + decl + v + 'void main() {\n  ' + body + '\n}\n', frag=frag, args=ARGS + rec + args, why=why, pred=pred))


def cut(w):
    """W words as the fewest attributes from byte 0"""
    out, o = [], 0
    while w: k = min(w, 4); out.append((k, 4 * o)); o += k; w -= k
    return out


def moved(at, first=1):
    """every attribute handed to an output as it is"""
    return 'gl_Position = pos;' + ''.join('\n  o%d = r%d;' % (k, k) for k in range(first, first + len(at))), [('o%d' % (k + first), 4 if f == 'h' else f) for k, (f, _) in enumerate(at)]


def fetch(name, s, at, step=1, inst=2, first=0, why=''):
    b, o = moved(at); w = sum(SIZE[f] for f, _ in at); off = at[0][1] if len(at) == 1 else min(x[1] for x in at)
    # Predicted where the rule of learn9's captures covers it: one step per instance, one run of words, at most 8 (the most any capture fetches at once).
    ok = step == 1 and w <= 8 and first == 0
    job(name, b, o, [(s, step, at)], inst, first, dict(stride=s, words=w, offset=off) if ok else None, why)


CORNER = 'float x = fma(%s, pos.x, %s * pos.z);\n  float y = fma(%s, pos.y, %s * pos.w);'
RECT = '''float ax = u.m[3][0] + u.m[0][0] * r1.x;
  float ay = u.m[1][1] * r1.y + u.m[3][1];
  float bx = u.m[3][0] + u.m[0][0] * r1.z;
  float by = u.m[1][1] * r1.w + u.m[3][1];
  float lx = min(ax, bx), hx = max(ax, bx), ly = min(ay, by) - u2.a.w, hy = max(ay, by) + u2.a.w;
  ''' + CORNER % ('hx', 'lx', 'hy', 'ly') + '''
  float px = (ax * 0.5 + 0.5) * u2.a.x, py = (1.0 - (ay * 0.5 + 0.5)) * u2.a.y;
  float rx = (bx * 0.5 + 0.5) * u2.a.x, ry = (1.0 - (by * 0.5 + 0.5)) * u2.a.y;
  bool s = ry < py;
  float sx = s ? rx : px, sy = s ? ry : py, tx = s ? px : rx, ty = s ? py : ry;
  float dx = tx - sx, dy = ty - sy;
  float l2 = fma(dy, dy, dx * dx);
  gl_Position = vec4(x, y, l2 == 0.0 ? -2.0 : 0.0, 1.0);
  f = sy + 0.5;
  g = ty + 0.5;'''
# a cubic of our own at two parameters t0, t1; p0..p3: the record's four points, w: a number of the record
CUBIC = '''vec2 e = ((p3 * t0 + p2) * t0 + p1) * t0 + p0;
  vec2 k = ((p3 * t1 + p2) * t1 + p1) * t1 + p0;
  vec2 a = u.m[0].xy * e.x + (u.m[1].xy * e.y + u.m[3].xy);
  vec2 b = u.m[0].xy * k.x + (u.m[1].xy * k.y + u.m[3].xy);
  vec2 lo = min(a, b) - u2.a.zw, hi = max(a, b) + u2.a.zw;
  ''' + CORNER % ('hi.x', 'lo.x', 'hi.y', 'lo.y') + '''
  vec2 p = vec2((a.x * 0.5 + 0.5) * u2.a.x, (1.0 - (a.y * 0.5 + 0.5)) * u2.a.y);
  vec2 q = vec2((b.x * 0.5 + 0.5) * u2.a.x, (1.0 - (b.y * 0.5 + 0.5)) * u2.a.y);
  bool c = q.y < p.y;
  vec2 s = c ? q : p, t = c ? p : q;
  float dx = t.x - s.x, dy = t.y - s.y;
  float sg = %s;
  gl_Position = vec4(x, y, fma(dy, dy, dx * dx) == 0.0 ? -2.0 : 0.0, 1.0);
  uv = s + 0.5;
  uw = vec2(dx / max(0.00001, dy), dy * sg / max(0.00001, abs(dx)));
  f = t.y + 0.5;
  g = w;'''
BITSIGN = 'uintBitsToFloat((floatBitsToUint(dx) & 0x80000000u) | 0x3f800000u)'
SEL = 'dx < 0.0 ? -1.0 : 1.0'
CUBOUT = [('uv', 2), ('uw', 2), ('f', 1), ('g', 1)]
REC40 = [(2, 0), (2, 8), (2, 16), (2, 24), (1, 32)]


def shaders():
    # ---- fetches by instances
    for s, w in ((4, 1), (8, 2), (12, 3), (16, 4), (20, 5), (24, 6), (28, 7), (32, 8), (20, 1), (20, 2), (20, 3), (20, 4), (24, 5), (28, 5), (32, 5), (40, 5), (40, 8), (40, 9), (40, 10), (48, 12), (64, 5)):
        fetch('fr_%d_%d' % (s, w), s, cut(w), why='record and words')
    for s, o, w in ((20, 16, 1), (20, 4, 4), (20, 8, 3), (24, 4, 5), (40, 20, 5), (40, 32, 2)): fetch('fo_%d_%d_%d' % (s, o, w), s, [(f, o + off) for f, off in cut(w)], why='from the middle of a record')
    for n, s, at in (('41', 20, [(4, 0), (1, 16)]), ('14', 20, [(1, 0), (4, 4)]), ('23', 20, [(2, 0), (3, 8)]), ('11111', 20, [(1, 4 * k) for k in range(5)]), ('4h', 24, [(4, 0), ('h', 16)]), ('4h1', 28, [(4, 0), ('h', 16), (1, 24)]), ('gap', 24, [(2, 0), (2, 12)]), ('rev', 20, [(1, 16), (4, 0)])):
        b, o = moved(at); w = sum(SIZE[f] for f, _ in at)
        job('fa_' + n, b, o, [(s, 1, at)], pred=dict(stride=s, words=w, offset=0) if n in ('41', '14', '23', '11111', '4h', '4h1') else None, why='cut of a record')
    for i, f in ((1, 0), (4, 0), (2, 1), (2, 3)): fetch('fr_20_5_i%d_%d' % (i, f), 20, cut(5), inst=i, first=f, why='instances and first instance')
    # ---- a step of more than one instance
    for d in (2, 3, 4, 5, 7, 8, 9, 16, 32, 255, 256): fetch('fd_40_10_%d' % d, 40, cut(10), d, 16, why='step')
    for s, w in ((20, 5), (24, 6), (32, 8), (16, 4), (8, 2)): fetch('fd_%d_%d_8' % (s, w), s, cut(w), 8, 16, why='step 8, other records')
    for f in (1, 8): fetch('fd_40_10_8_f%d' % f, 40, cut(10), 8, 16, f, why='step 8, a first instance')
    for d in (1, 2, 4, 8, 16):
        at = [(2, 0)]; r = cut(10); b, o = moved(at + r)
        job('ft_%d' % d, b, o, [(8, 1, at), (40, d, r)], 16, why='two bindings')
    b, o = moved([(2, 0), (4, 0)]); job('ft_16_1', b, o, [(8, 1, [(2, 0)]), (16, 1, [(4, 0)])], 16, why='two bindings, small'); job('ft_16_8', b, o, [(8, 1, [(2, 0)]), (16, 8, [(4, 0)])], 16, why='two bindings, small')
    # ---- the instance number
    I, V = 'float(gl_InstanceIndex)', 'float(gl_VertexIndex)'
    P0, one = 'gl_Position = pos;\n  ', [('f', 1)]
    job('id_i', P0 + 'f = %s;' % I, one); job('id_v', P0 + 'f = %s;' % V, one); job('id_iv', P0 + 'f = %s;\n  g = %s;' % (I, V), [('f', 1), ('g', 1)])
    job('id_raw', P0 + 'f = intBitsToFloat(gl_InstanceIndex);', one); job('id_i_f3', P0 + 'f = %s;' % I, one, args=' inst=1,3', why='needs no record')
    for w in (1, 2, 3, 4, 5, 8):
        b, o = moved(cut(w)); job('id_i_%d' % w, b + '\n  f = %s;' % I, o + one, [(4 * w, 1, cut(w))], why='beside %d words' % w)
        if w in (1, 4): job('id_iv_%d' % w, b + '\n  f = %s + %s;' % (I, V), o + one, [(4 * w, 1, cut(w))])
    job('id_i_f1', P0 + 'v = r1;\n  f = %s;' % I, [('v', 4), ('f', 1)], [(16, 1, [(4, 0)])], 2, 1)
    for n, e in (('and7', 'float(gl_InstanceIndex & 7)'), ('and3', 'float(gl_InstanceIndex & 3)'), ('and15', 'float(gl_InstanceIndex & 15)'), ('shr3', 'float((gl_InstanceIndex & 0xffff) >> 3)'), ('shr2', 'float((gl_InstanceIndex & 0xffff) >> 2)'), ('shr4', 'float((gl_InstanceIndex & 0xffff) >> 4)'),
                 ('t', 'float(gl_InstanceIndex & 7) * 0.125'), ('t1', '(float(gl_InstanceIndex & 7) + 1.0) * 0.125')): job('id_' + n, P0 + 'f = %s;' % e, one, why='what path cubic makes of it')
    # ---- reciprocals: source V0-V7 (the vertex's place and a record), a temporary, a uniform; results alone, in a product, several at once
    R8 = [(32, 1, cut(8))]; C = 'xyzw'
    for k in range(4): job('rc_v%d' % k, P0 + 'f = 1.0 / pos.%s;' % C[k], one)
    for k in range(8): job('rc_r%d' % k, P0 + 'f = 1.0 / r%d.%s;\n  v = r1;\n  w = r2;' % (k // 4 + 1, C[k % 4]), [('f', 1), ('v', 4), ('w', 4)], R8)
    for n, e in (('u0', '1.0 / u2.a.x'), ('u1', '1.0 / u2.b.y'), ('u2', '1.0 / u2.c.z'), ('neg', '-1.0 / r1.x'), ('nsrc', '1.0 / -r1.y'), ('abs', '1.0 / abs(r1.x)'), ('nabs', '1.0 / -abs(r1.z)'), ('tmp', '1.0 / (r1.x * r1.y)'), ('add', '1.0 / (r1.x + r2.y)'), ('max', '1.0 / max(0.00001, r1.x)'),
                 ('maxabs', '1.0 / max(0.00001, abs(r1.x))'), ('mul', 'r2.x / r1.x'), ('mul2', '(r2.x * r2.y) / (r1.x - r1.y)'), ('half', '0.5 / r1.x'), ('rr', '1.0 / (1.0 / r1.x + r2.y)'), ('sat', 'clamp(1.0 / r1.x, 0.0, 1.0)')): job('rc_' + n, P0 + 'f = %s;' % e, one, R8)
    for n in (2, 3, 4): job('rc_x%d' % n, P0 + 'v = vec4(%s);' % ', '.join('1.0 / r1.%s' % C[k] if k < n else 'r2.x' for k in range(4)), [('v', 4)], R8, why='several alive')
    for n in (2, 4): job('rc_xt%d' % n, P0 + 'precise vec4 a = r1 * r2;\n  v = vec4(%s);' % ', '.join('r2.w / a.%s' % C[k] if k < n else 'a.w' for k in range(4)), [('v', 4)], R8)
    # ---- bits
    B = 'floatBitsToUint(%s)'
    for n, e in [('and_%x' % k, B % 'r1.x' + ' & 0x%xu' % k) for k in (1, 7, 0xff, 0xffff, 0xffff0000, 0x7fffffff, 0x80000000)] + [('or_%x' % k, B % 'r1.x' + ' | 0x%xu' % k) for k in (1, 7, 0xffff, 0x3f800000, 0x80000000)] + \
            [('xor_%x' % k, B % 'r1.x' + ' ^ 0x%xu' % k) for k in (1, 0x80000000)] + [('shr_%d' % k, B % 'r1.x' + ' >> %d' % k) for k in (1, 3, 4, 16, 31)] + [('shl_%d' % k, B % 'r1.x' + ' << %d' % k) for k in (1, 3, 5)] + \
            [('and_r%d' % k, B % ('r%d.%s' % (k // 4 + 1, C[k % 4])) + ' & 0x80000000u') for k in range(1, 8)] + [('and_rr', B % 'r1.x' + ' & ' + B % 'r2.y'), ('and_ru', B % 'r1.x' + ' & ' + B % 'u2.b.y'), ('or_rr', B % 'r1.y' + ' | ' + B % 'r2.z'), ('or_ru', B % 'r1.y' + ' | ' + B % 'u2.c.x')]:
        job('bo_' + n, P0 + 'f = uintBitsToFloat(%s);' % e, one, R8)
    for k in range(3): job('bo_sign%d' % k, P0 + 'float dx = %s;\n  f = r2.w * %s;' % (('r1.x', 'r1.y - r2.x', 'r2.z * r1.w')[k], BITSIGN), one, R8, why='the sign as path cubic takes it')
    # ---- the whole shapes
    for n, s, at, c in (('5', 20, [(4, 0), (1, 16)], 'h = r2;'), ('4', 20, [(4, 0)], '')):
        job('pr_' + n, RECT + ('\n  ' + c if c else ''), [('f', 1), ('g', 1)] + ([('h', 1)] if c else []), [(s, 1, at)], why='path rect')
    pts = 'vec2 p0 = r%d, p1 = r%d, p2 = r%d, p3 = r%d;\n  float w = r%d;\n  '
    T1 = 'float t0 = r1.x, t1 = r1.y;\n  ' + pts % (2, 3, 4, 5, 6)
    T2 = 'float i = float(gl_InstanceIndex & 7);\n  float t0 = i * 0.125, t1 = (i + 1.0) * 0.125;\n  ' + pts % (1, 2, 3, 4, 5)
    T3 = 'float t0 = r6.x, t1 = r6.y;\n  ' + pts % (1, 2, 3, 4, 5)
    for n, g in (('b', BITSIGN), ('s', SEL)):
        job('pc_two_' + n, T1 + CUBIC % g, CUBOUT, [(8, 1, [(2, 0)]), (40, 8, REC40)], 16, why='path cubic: a page of parameters, records every 8')
        job('pc_id_' + n, T2 + CUBIC % g, CUBOUT, [(40, 8, REC40)], 16, why='path cubic: the instance number')
        job('pc_one_' + n, T3 + CUBIC % g, CUBOUT, [(48, 1, REC40 + [(2, 40)])], 16, why='path cubic: the record copied with its parameters')
    assert len({x['name'] for x in OUT}) == len(OUT) and all(len(x['name']) < 40 for x in OUT)
    return OUT


# two fetches, the second by instances, the start; behind it, where the record is read from its middle: an address of its own in front of the second control (learn9 v9_in_c_*, v9_in_w)
CODE = {False: (0x00400195, 0x00508318, 0xfc00a04a), True: (0x00400195, 0x00508419, 0xfc00b052)}


def data(p):
    """the vertex PDS data `platform/src/uivert.rs` (Instances::data) gives: (word, value); addresses, the first buffer's size and the start are left out"""
    c = 14 if p['offset'] else 12
    return {0: 16, 1: p['stride'], 5: 0, 6: 4, 7: 7, 11: 0, c: 1 << 31 | 4 << 13 | p['words'], c + 1: 0xd, c + 4: 0}


def main(d):
    import gen, learn
    d = os.path.abspath(d); name = os.path.basename(d); S = shaders()
    if os.path.isdir(d + '/out') and os.listdir(d + '/out'): raise SystemExit(d + '/out exists: already run')
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/push/lists')
    bad = gen.compile_all(S, d + '/push'); shutil.move(d + '/push/src', d + '/src')
    if bad: print('COMPILE FAILURES:', *bad[:10], sep='\n  '); return 1
    learn.package(d, name, [], S)
    json.dump(S, open(d + '/spec.json', 'w'), indent=0)
    P = [x for x in S if x['pred']]
    open(d + '/pred.txt', 'w').write(PRED + ''.join('FETCH %s stride=%d words=%d offset=%d code=%s data=%s\n' % (x['name'], x['pred']['stride'], x['pred']['words'], x['pred']['offset'], ','.join('%08x' % c for c in CODE[x['pred']['offset'] != 0]), ','.join('%d:%x' % kv for kv in sorted(data(x['pred']).items()))) for x in P))
    h = lambda f: hashlib.sha256(open(f, 'rb').read()).hexdigest()
    open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % h(d + '/pred.txt'))
    n = len(S); div = sum(any(b[1] != '1' for b in [y.split(':')[0].split('x') for y in x['args'].split('rec=')[1].split('/')[1:]]) for x in S if 'rec=' in x['args'])
    open(d + '/README.txt', 'w').write(README % dict(name=name, n=n, jobs=sum(1 for l in open(d + '/jobs.txt') if not l.startswith('#')), pred=len(P), rec=sum('rec=' in x['args'] for x in S), div=div, sec=round(0.7 * n + 10)))
    print('%s: %d shaders, %d predicted fetches, %d need the step of more than one instance' % (d, n, len(P), div)); return 0


PRED = '''Frozen before the run. FETCH: vertex PDS code word for word, and the data words named (index:value); addresses, sizes and the start are the draw's.
THE BAR: every FETCH line right. Then our fetch by instances takes records of any multiple of 4 bytes up to 64 and 1 to 8 words, path rect's 20 and 5 among them. One miss of a line
with offset 0 and the refusal stays (vert-instances). A miss of an fo_ or fa_ line alone keeps the refusal for records read from the middle, or cut that way.
Everything else is open: captured to be read, nothing is claimed.
'''
README = '''%(name)s (prepared 2026-12-23 by pvr/sh/gencapvin.py, NOT run). Own GLSL, %(n)d vertex programs with a small fragment program each, %(jobs)d jobs.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in none of push/captri, captri_stop, captri_fstop (checked at
  build). push/captri_stop is learn9's with one more option (rec=: attributes by instances, their own records and steps).
What for: path rect (4.6 %% of the binds) reads 5 words of a 20-byte record by instances, captures show 4 and 6 of 24; path cubic (4.6 %%) needs a record every 8 instances and the instance
  number modulo 8, a reciprocal, and a sign taken by bits.
%(div)d shaders need vertexAttributeInstanceRateDivisor. Without it they say "FAIL vertexAttributeInstanceRateDivisor missing -8", which counts as bad= in their job and is a result too.
Per job: "RESULT LIST ... ok=N bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/%(name)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/%(name)s --phone /data/local/tmp/smelt%(name)s
Time: about %(sec)d s (0.7 s a shader, from learn3).
After the run:  grep -l "^REC " out/*.out | wc -l  must print %(rec)d (less those without the step); then  python3 pvr/sh/gencapvin.py read $PVRSP/%(name)s
Predictions: %(pred)d fetches, pred.txt, frozen by pred.sha256; the bar is written there.
'''


def words(p):
    """-> (vertex block, PDS code, PDS data) of a dump"""
    d = open(p, 'rb').read(); o, b = 0, []
    while o + 24 <= len(d): va, n, _ = struct.unpack_from('<QQQ', d, o); b.append((va, o + 24, n)); o += 24 + n
    def rd(a, n):
        r = []
        for k in range(n):
            x = next((x for x in b if x[0] <= a + 4 * k and a + 4 * k + 4 <= x[0] + x[2]), None)
            if not x: break
            r.append(struct.unpack_from('<I', d, x[1] + a + 4 * k - x[0])[0])
        return r
    s = rd(0xeb00002000, 64); i = next(k for k in range(len(s) - 6) if s[k] >> 24 == 8 and s[k] & 0xff0000 and s[k + 1] & 0xffff00ff == 0x04020000); v = s[i:i + 6]
    c = rd(0xda00000000 + ((v[2] & 0xffffff) << 4), 16); e = next(k for k, x in enumerate(c) if x >> 28 == 0xf and x >> 26 & 1)
    return v, c[:e + 1], rd(0xda00000000 + v[4], (v[3] >> 1 & 0x3f) * 4 - 4)


def read(d, verbose):
    h = hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest()
    if open(d + '/pred.sha256').read().split()[0] != h: raise SystemExit('pred.txt is not the frozen one')
    ok = bad = none = 0; seen = set()
    for l in open(d + '/pred.txt'):
        if not l.startswith('FETCH '): continue
        f = l.split(); name = f[1]; kv = dict(x.split('=', 1) for x in f[2:]); seen.add(name); p = '%s/out/%s.va.ta3d' % (d, name)
        if not os.path.exists(p): none += 1; print('NO DUMP', name); continue
        v, c, w = words(p); miss = [] if c == [int(x, 16) for x in kv['code'].split(',')] else ['code ' + ' '.join('%08x' % x for x in c)]
        miss += ['data %s: %x, predicted %s' % (i, w[int(i)] if int(i) < len(w) else -1, x) for i, x in (y.split(':') for y in kv['data'].split(',')) if int(i) >= len(w) or w[int(i)] != int(x, 16)]
        ok += not miss; bad += bool(miss)
        if miss: print('MISS', name, '; '.join(miss))
    print('FETCH: %d right, %d wrong, %d without a dump' % (ok, bad, none))
    for x in json.load(open(d + '/spec.json')):
        p = '%s/out/%s.va.ta3d' % (d, x['name'])
        if x['name'] in seen or not os.path.exists(p) or not (verbose or x['fam'] in ('fd', 'ft', 'id')): continue
        v, c, w = words(p); print('OPEN %-14s regs %d code %s data %s' % (x['name'], v[3] >> 22, ' '.join('%08x' % y for y in c), ' '.join('%x' % y for y in w)))
    return bool(bad or none)


if __name__ == '__main__':
    if len(sys.argv) > 2 and sys.argv[1] == 'read': sys.exit(read(sys.argv[2], '-v' in sys.argv))
    if len(sys.argv) != 2: raise SystemExit(__doc__)
    sys.exit(main(sys.argv[1]))
