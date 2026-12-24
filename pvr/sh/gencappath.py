#!/usr/bin/env python3
"""Capture package cappath: what path_blit_frag_lph still needs, and iOS's other path fragments in our own GLSL (VERTEX-NOTES, 2026-12-24). Compile only, nothing is submitted.
usage: gencappath.py OUTDIR            writes the package (needs GLSLC, NDK; as learn.py)
       gencappath.py read OUTDIR [-v]  scores the frozen predictions on OUTDIR/out; -v: the open ones' words too
 ios_*   the five functions, written out of what they compute, in iOS's state of the targets
 rs_K    one of eight inputs rounded to half, the K-th;  rn_N: N of them;  ra_*: a sum, a product, a clamped value rounded
 tr_N    colour 2 read out of the tile with N inputs alive: the read's register
 b0_*, b1_*  path_blit into colour 0 and into colour 1, whole and with one thing left out"""
import hashlib, json, os, shutil, sys
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
HEAD = '#version 450\n#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require\n'
TARGETS = 'format=bgra8 natt=3 attfmts=rgba16f,r32f'
READ = 'layout(input_attachment_index = 2, set = 0, binding = 2) uniform subpassInput ip;\n'
U = 'layout(std140, set = 0, binding = 3) uniform U { layout(offset = 0) float g; } u;\n'
OUTS = {0: 'layout(location = 0) out vec4 o;\n', 1: 'layout(location = 1) out vec4 o1;\n', 2: 'layout(location = 2) out float c;\n'}
VERT = '''#version 450
layout(push_constant) uniform P { vec2 v[3]; int n; } p;
%svoid main() {
  int t = gl_VertexIndex / 3; vec2 cc = p.v[gl_VertexIndex %% 3];
  float y = ((cc.y + 1.0) * 0.5 + float(t)) / float(p.n) * 2.0 - 1.0;
  gl_Position = vec4(cc.x, y, 0.5, 1.0);
%s}
'''
TY = {1: 'float', 2: 'vec2', 3: 'vec3', 4: 'vec4'}
OUT = []


def job(name, inputs, outs, body, tgt, read=False, uniform=False, flat=False, why=''):
    """inputs: [(name, components)], at locations from 0 on"""
    q = 'flat ' if flat else ''
    dec = lambda way: ''.join('layout(location = %d) %s%s %s %s;\n' % (k, q, way, TY[c], n) for k, (n, c) in enumerate(inputs))
    f = HEAD + (READ if read else '') + (U if uniform else '') + dec('in') + ''.join(OUTS[o] for o in outs) + 'void main() {\n  ' + body + '\n}\n'
    v = VERT % (dec('out'), ''.join('  %s = %s(cc.x + %d.0);\n' % (n, TY[c], k) for k, (n, c) in enumerate(inputs)))
    args = '%s need16=1%s%s dyn=%d tgt=%d' % (TARGETS, ' ubo=1' if uniform else '', ' inatt=1 inattk=2' if read else '', 2 if read else 1, tgt)
    OUT.append(dict(name=name, kind='f', fam=name.split('_')[0], frag=f, vert3=v, args=args, vars={}, attrs={}, held=False, pred=None, twin=None, why=why))


H = lambda x, t='': '%s(float16_t%s(%s))' % ({'': 'float', '3': 'vec3', '4': 'vec4'}[t], '' if not t else '', x) if not t else 'vec%s(f16vec%s(%s))' % (t, t, x)
EIGHT = [('a', 4), ('b', 4)]
NAMES = ['a.x', 'a.y', 'a.z', 'a.w', 'b.x', 'b.y', 'b.z', 'b.w']


def blit(p, outs, tgt):
    """path_blit: s = |colour 2| held to 0..1; q = colour * s; colour 0 = (q.rgb * g, q.a) or colour 1 = q; colour 2 = 0. In iOS's module the colour, the read, all of q, g and q.rgb * g are
    rounded to half, in this order (read from its operations on this Mac). It also chooses between two reads by a branch and loads g through an address; neither is asked for here"""
    def one(name, col='h', load='h', prod='h', g='h', absolute=True, clamp=True, zero=True, used=True, why=''):
        r = lambda how, x, t='': H(x, t) if how == 'h' else x
        k = r(load, 'subpassLoad(ip).x'); k = 'abs(%s)' % k if absolute else k; k = 'clamp(%s, 0.0, 1.0)' % k if clamp else k
        b = 'float k = %s;\n  vec4 q = %s;\n  ' % (k, r(prod, '%s * k' % r(col, 'color', '4'), '4'))
        if 0 in outs: b += 'o = vec4(%s, q.a);' % (r(prod, 'q.rgb * %s' % r(g, 'u.g'), '3') if used else 'q.rgb')
        else: b += 'o1 = q;'
        job('%s_%s' % (p, name), [('color', 4)], [o for o in outs if zero or o != 2], b + ('\n  c = 0.0;' if zero else ''), tgt, True, 0 in outs and used, True, why)
    one('ios', why='whole')
    one('f32', col='', load='', prod='', g='', why='no half at all')
    one('col', col='', why='the colour not rounded'); one('load', load='', why='the read not rounded'); one('prod', prod='', why='the products not rounded')
    one('noabs', absolute=False); one('noclamp', clamp=False)
    if 0 in outs: one('g', g='', why='the uniform not rounded'); one('nog', used=False, why='without the uniform')
    if 0 in outs: one('keep', zero=False, why='colour 2 undefined')


def shaders():
    job('ios_clear2', [], [2], 'c = 0.0;', 1, why='path_clear'); job('ios_clear1', [], [0, 1], 'o = vec4(0.0);\n  o1 = vec4(0.0);', 4, why='attachment_clear')
    rect = 'float hi = min(gl_FragCoord.y + 1.0, p1y);\n  float lo = max(gl_FragCoord.y, p0y);\n  float s = clamp(hi - lo, 0.0, 1.0);\n  c = %s * w;'
    three = [('p0y', 1), ('p1y', 1), ('w', 1)]
    job('ios_rect', three, [2], rect % H('s'), 2, why='path_rect'); job('ios_rect_f', three, [2], rect % 's', 2, why='path_rect, not rounded')
    job('ios_cubic', [('p0', 2), ('dv', 2), ('p1y', 1), ('w', 1)], [2], '''float y0 = max(gl_FragCoord.y, p0.y), y1 = min(gl_FragCoord.y + 1.0, p1y);
  float x0 = gl_FragCoord.x - p0.x, x1 = gl_FragCoord.x + 1.0 - p0.x, d = y0 - p0.y;
  float h = clamp(y1 - y0, 0.0, 1.0);
  float a = min(clamp(dv.y * x1 - d, 0.0, 1.0), h), b = min(clamp(dv.y * x0 - d, 0.0, 1.0), h);
  float m = dv.x > 0.0 ? b + a : h * 2.0 - (b + a);
  float r0 = clamp(x1 - d * dv.x, 0.0, 1.0), r1 = clamp(x1 - (y1 - p0.y) * dv.x, 0.0, 1.0);
  c = (min(r0, r1) * h + m * 0.5 * abs(r0 - r1)) * w;''', 2, why='path_cubic')
    # ---- roundings to half into colour 2, which keeps all 32 bits: a sum of products, so that every input stays in a register of its own
    S = lambda t: 'precise float s = %s;\n  c = s;' % ' + '.join('%s * %s' % (t[i], t[(i + 3) % len(t)]) for i in range(len(t)))
    for k in range(8): job('rs_%d' % k, EIGHT, [2], 'float r = %s;\n  %s' % (H(NAMES[k]), S(['r' if i == k else n for i, n in enumerate(NAMES)])), 1, flat=True, why='the source register')
    for n in range(2, 9): job('rn_%d' % n, EIGHT, [2], S([H(x) if i < n else x for i, x in enumerate(NAMES)]), 1, flat=True, why='several')
    for n, e in (('sum', 'a.x + a.y'), ('mul', 'a.x * a.y'), ('fma', 'fma(a.x, a.y, a.z)'), ('sat', 'clamp(a.x + a.y, 0.0, 1.0)'), ('neg', '-a.x'), ('abs', 'abs(a.x)')):
        job('ra_' + n, EIGHT, [2], 'precise float r = %s;\n  c = r * b.x + b.y;' % H(e), 1, flat=True, why='what is rounded')
        job('rb_' + n, EIGHT, [2], 'precise float r = %s;\n  c = r * b.x + b.y;' % e, 1, flat=True, why='the same, not rounded')
    # ---- the tile's word into a register: N inputs alive. Nothing but what was read is multiplied by itself: that tells its register without the word that names it
    for n in range(9): job('tr_%d' % n, EIGHT if n > 4 else EIGHT[:1] if n else [], [2], 'float k = subpassLoad(ip).x;\n  precise float s = k * k%s;\n  c = s;' % ''.join(' + %s * k' % NAMES[i] for i in range(n)), 1, True, flat=True, why='the read\'s register')
    blit('b0', [0, 2], 3); blit('b1', [1, 2], 6)
    assert len({x['name'] for x in OUT}) == len(OUT)
    return OUT


# iOS's live programs, by the hash of their words (little endian); the words themselves stay on the Mac that read them
LIVE = {'ios_clear2': 'path_clear', 'ios_clear1': 'attachment_clear', 'ios_rect': 'path_rect', 'ios_cubic': 'path_cubic'}


def digest(words):
    return hashlib.sha256(b''.join(w.to_bytes(4, 'little') for w in words)).hexdigest()


def tile_word(register):
    """colour 2 at the tile's word 3 into this register: number in bits 12, 8, 13 (seen: 0, 1, 2, 3, 5), word in bits 15, 14; bits 6, 7, 9, 11, 16-19 are slots, waits and marks and are not compared"""
    return 0x8020000c | 0xc020 | (register & 1) << 12 | (register >> 1 & 1) << 8 | (register >> 2 & 1) << 13


MASK = 0xfff0f53f                                               # what tile_word names


def main(d):
    import gen, learn
    d = os.path.abspath(d); name = os.path.basename(d); S = shaders(); live = {}
    for l in open(os.path.join(os.environ['PVRSP'], 'hybrid/vert/livefrag/programs.tsv')):
        n, w = l.rstrip('\n').split('\t'); live[n] = digest([int(x, 16) for x in w.split()])
    if os.path.isdir(d + '/out') and os.listdir(d + '/out'): raise SystemExit(d + '/out exists: already run')
    shutil.rmtree(d, ignore_errors=True); os.makedirs(d + '/push/lists')
    bad = gen.compile_all(S, d + '/push'); shutil.move(d + '/push/src', d + '/src')
    if bad: print('COMPILE FAILURES:', *bad[:10], sep='\n  '); return 1
    learn.package(d, name, [], S)
    json.dump(S, open(d + '/spec.json', 'w'), indent=0)
    reads = [x['name'] for x in S if x['fam'] == 'tr']; local = sum('inatt=1' in x['args'] for x in S)
    open(d + '/pred.txt', 'w').write(PRED + ''.join('WORDS %s %s\n' % (k, live[v]) for k, v in LIVE.items()) + ''.join('READ %s\n' % n for n in reads))
    open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest())
    jobs = sum(1 for l in open(d + '/jobs.txt') if not l.startswith('#'))
    open(d + '/README.txt', 'w').write(README % dict(name=name, n=len(S), jobs=jobs, reads=local, tgt=len(S), sec=round(0.7 * len(S) + 10)))
    print('%s: %d shaders in %d jobs, %d WORDS and %d READ predictions' % (d, len(S), jobs, len(LIVE), len(reads))); return 0


PRED = '''Frozen before the run.
WORDS name sha256: the per-pixel program up to its end is the vendor's live one for iOS's function, word for word (hash of the words, little endian).
  THE BAR: each stands for itself. A miss says that the vendor makes another program of our GLSL than of iOS's module, and nothing about the module compile. ios_cubic is the least sure.
READ name: the word that reads colour 2 out of the tile names the register that is multiplied by itself behind it (nothing but the value read is): number in bits 12, 8, 13; the tile's word 3 in bits 14, 15; every other bit but
  6, 7, 9, 11 and 16-19 as in 8020c02c. Registers 0, 1, 2, 3 and 5 were seen in captures of ours, 6 and 7 in iOS's programs alone.
  THE BAR: every line right, and at least one of 4, 6 or 7 among them. Then a read may name registers 0 to 7. One miss and only those seen stay allowed.
Everything else is open: captured to be read, nothing is claimed.
'''
README = '''%(name)s (written by pvr/sh/gencappath.py, NOT run). Own GLSL, %(n)d fragment programs with a small vertex program each, %(jobs)d jobs.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in none of push/captri, captri_stop, captri_fstop (checked at
  build). push/captri_stop is learn9's and capvin's with one more state of the targets (tgt=6: colour 1 premultiplied over, colour 2 written).
What for: path_blit_frag_lph (6,182 binds of run1, 4.6 %%) rounds to half in groups nobody has read, and reads the tile into registers 6 and 7. The other four functions are here to see
  whether the vendor makes iOS's live programs of our GLSL.
Not as in iOS: its module reads the tile through VK_EXT_shader_tile_image, behind a branch, and loads the scale through an address; here dynamic rendering's local read and a uniform. So no
  words are predicted for b0_* and b1_*: they are for the forms of the groups, not for iOS's program.
Needs shaderFloat16, independentBlend and dynamicRenderingLocalRead (learn8 had all three). Without one a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=N bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(name)s --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/%(name)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/%(name)s --phone /data/local/tmp/smelt%(name)s
Time: about %(sec)d s (0.7 s a shader, from learn3).
After the run:  grep -l "^TGT " out/*.out | wc -l  must print %(tgt)d,  grep -l "LOCAL READ on" out/*.out | wc -l  %(reads)d; then  python3 pvr/sh/gencappath.py read $PVRSP/%(name)s
'''


def program(p):
    import learn
    return [tuple(g) for g in learn.program(p)]


def read_register(G):
    """(read word, the register of the one value that is multiplied by itself behind it), or None and why"""
    import fdec, norm
    k = next((i for i, g in enumerate(G) if len(g) == 1 and g[0] >> 20 == 0x802 and g[0] & 15 == 12), None)
    if k is None: return None, 'no read'
    r = set()
    for g in G[k + 1:]:
        if norm.cls(g) != 'float' or len(g) == 1 and g[0] & 15 == 10: continue
        try: d = fdec.decode(g, (55, 56))
        except fdec.Open as e: return (G[k][0], None), 'a group behind it: %s' % e
        if d['op'] in ('mul', 'fma') and d['A'][:2] == d['B'][:2] and d['A'][0] == 'R': r.add(d['A'][1])
    return (G[k][0], r.pop() if len(r) == 1 else None), 'no one square' if len(r) else ''


def read(d, verbose):
    if open(d + '/pred.sha256').read().split()[0] != hashlib.sha256(open(d + '/pred.txt', 'rb').read()).hexdigest(): raise SystemExit('pred.txt is not the frozen one')
    c, regs, said = {}, set(), set()
    def count(k, ok): c.setdefault(k, [0, 0, 0])[ok] += 1
    for l in open(d + '/pred.txt'):
        f = l.split()
        if not f or f[0] not in ('WORDS', 'READ') or l.startswith(('WORDS name', 'READ name')): continue
        p = '%s/out/%s.va.ta3d' % (d, f[1]); said.add(f[1])
        if not os.path.exists(p): count(f[0], 2); print('NO DUMP', f[1]); continue
        G = program(p)
        if f[0] == 'WORDS': ok = digest([w for g in G for w in g]) == f[2]; why = '%d words' % sum(map(len, G))
        else:
            x, why = read_register(G); ok = bool(x) and x[1] is not None and x[0] & MASK == tile_word(x[1]) & MASK
            if ok: regs.add(x[1])
            elif x: why += ' %08x' % x[0]
        count(f[0], 0 if ok else 1)
        if not ok: print('MISS', *f[:2], why)
    for k, (a, b, n) in c.items(): print('%s: %d right, %d wrong, %d without a dump' % (k, a, b, n))
    print('registers a read was used from:', sorted(regs), '-> the bar' if regs & {4, 6, 7} and not c['READ'][1] + c['READ'][2] else '-> below the bar')
    if verbose:
        for x in json.load(open(d + '/spec.json')):
            p = '%s/out/%s.va.ta3d' % (d, x['name'])
            if os.path.exists(p): print('OPEN', x['name'], '|', x['why']); print('\n'.join('    ' + ' '.join('%08x' % w for w in g) for g in program(p)))
    return any(b + n for _, b, n in c.values())


if __name__ == '__main__':
    if len(sys.argv) > 2 and sys.argv[1] == 'read': sys.exit(read(os.path.abspath(sys.argv[2]), '-v' in sys.argv))
    if len(sys.argv) != 2: raise SystemExit(__doc__)
    sys.exit(main(sys.argv[1]))
