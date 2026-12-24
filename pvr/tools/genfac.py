#!/usr/bin/env python3
"""genfac.py OUT: capture package: does the vendor round iOS's half factor as our programs do? (SOLVER-NOTES round 11). OUT must not exist and must lie outside
any repository: push/tex/i_* hold metal2vulkan's modules of iOS's shaders, which never go into git.
       genfac.py --score OUT [-v]   after the run: iOS's module against our GLSL twin, pixel by pixel, and both against the two models of pred.json
       genfac.py --forms OUT      the second package: the same shaders translated for a device with 16-bit arithmetic, which the phone is, in both ways metal2vulkan knows
       genfac.py --live OUT       the third: the very modules the running iDroid hands to the driver (M2V_DUMP_SPIRV), byte for byte; --score3 OUT after its run
       genfac.py --score2 OUT     after its run: which of the two gives the vendor programs of iOS's live passes, word for word (LIVE), and what the pictures say
Modules: $PVRSP/vcomp/all (every pipeline of the recording, by metal2vulkan with the runtime-floor profile). Push layouts: metal2vulkan's description of the pipeline,
DESC (json: id -> {n: line of vcomp/all/jobs.tsv, desc}). Program: pvr/capfac.c."""
import hashlib, json, os, re, shutil, struct, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..', 'sh')]
P = os.environ.get('PVRSP', '/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17'); DESC = os.environ.get('FACDESC', P + '/learn4work/hfac/desc.json')
W, H = 256, 32
FACTORS = [('025', 0x3400), ('05', 0x3800), ('075', 0x3a00), ('0921', 0x3b5f), ('099', 0x3bec), ('1', 0x3c00), ('15', 0x3e00)]      # 0.9214 is the recording's
# id of the recording's fragment pipeline, name, blended, formula of the colour and of alpha (h: the factor), drawn with factors
SHAPES = [('9752b261fd74', 'aaa', 1, 's.aaa * h', 's.a', 1), ('bfe42f24256d', 'rgb', 1, 's.rgb * h', 's.a', 1), ('90eaf11a23b9', 'abg', 1, 's.abg * h', 's.r', 1), ('bae87d0a98ec', 'rrr', 1, 's.rrr * h', 's.r', 1),
          ('72226759601b', 'rgb1', 0, 's.rgb * h', '1.0', 1), ('f043a3de060b', 'rgb1c', 0, 's.rgb * h', '1.0', 1), ('02f955d5e602', 'rgb1b', 0, 's.rgb * h', '1.0', 1), ('78ae5b5220af', 'col', 0, 'col.rgb * h', 'col.a', 1), ('78ae5b5220af', 'colb', 1, 'col.rgb * h', 'col.a', 1),
          ('526254703fd0', 'cola', 1, 'col.rgb * s.aaa * h', 'col.a * s.a', 1), ('acb7cf1852c2', 'colrgb', 1, 'col.rgb * s.rgb * h', 'col.a * s.a', 1), ('b27d937c232d', 'dither', 1, None, None, 1), ('c073b8715c23', 'ditherc', 1, None, None, 1), ('d3b4f251f0c2', 'dithercol', 1, None, None, 1),
          # controls: the same shaders with constant 42 off, whose vendor programs are known from iOS's live passes
          ('feea60a371d5', 'c_aaa', 1, 's.aaa', 's.a', 0), ('e7c68a746a8b', 'c_rgb', 1, 's.rgb', 's.a', 0), ('60a0454bd253', 'c_col', 0, 'col.rgb', 'col.a', 0), ('fd9577962040', 'c_cola', 1, 'col.rgb * s.aaa', 'col.a * s.a', 0), ('2b53e774d27c', 'c_colrgb', 1, 'col.rgb * s.rgb', 'col.a * s.a', 0),
          ('a934a2b88539', 'c_id', 0, 's.rgb', 's.a', 0)]
TWIN = '''#version 460
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
layout(buffer_reference, std430, buffer_reference_align = 4) readonly buffer Q { uint w[64]; };
%(push)s
layout(set = 1, binding = 0) uniform texture2D tex[65536];
layout(set = 1, binding = 2) uniform sampler smp[4000];
%(vary)s
layout(location = 0) out vec4 o;
uint word(uvec2 a, uint b) { uint c; uint lo = uaddCarry(a.x, 0x80000000u + b, c); return Q(uvec2(lo, a.y + c)).w[0]; }
void main() {
%(body)s
}
'''


def half(x): return struct.unpack('<e', struct.pack('<e', max(min(x, 65504.0), -65504.0)))[0]
def f32(x): return struct.unpack('<f', struct.pack('<f', x))[0]
def bits(h): return struct.unpack('<e', struct.pack('<H', h))[0]
def rnd(a):
    M = 0xffffffff; a ^= a >> 16; a = a * 0x45d9f3b & M; a ^= a >> 16; a = a * 0x45d9f3b & M; return a ^ a >> 16
def texel(x, y):
    y %= 16
    if y == 0: return (x,) * 4
    if y == 1: return (x, x, x, 255)
    if y == 2: return (x, 255 - x, x ^ 0x5a, 255)
    if y == 3: return (3 * x & 255, 5 * x & 255, 7 * x & 255, x)
    w = rnd(x | y << 8 | 0x10000); return tuple(w >> 8 * i & 255 for i in range(4))
COL = [[0x3c00] * 4, [0x3800] * 4, [0x3400, 0x3800, 0x3a00, 0x3c00], [0x3a46, 0x3646, 0x3246, 0x3c00], [0x2e66, 0x34cd, 0x399a, 0x3b33], [0x3c00, 0, 0x3c00, 0x3800], [0x3024, 0x3424, 0x3636, 0x3824], [0x3b5f] * 4]
u8 = lambda x: int(min(max(x, 0.0), 1.0) * 255 + 0.5)


def model(colour, alpha, h, round_each):
    """the first 16 rows (one colour a row) as words B | G << 8 | R << 16 | A << 24. round_each: as metal2vulkan's module says it: the texel and every product rounded
    to half; else as our programs compute: f32, one rounding at the end. Blending is over 0, so it changes nothing"""
    R = half if round_each else f32; out = []
    for y in range(16):
        c = [bits(v) for v in COL[y % 8]]
        for x in range(W):
            s = [R(f32(v / 255)) for v in texel(x, y)]; env = {'s': s, 'col': c}
            def val(e, i):
                r = None
                for t in e.split(' * '):
                    v = h if t == 'h' else 1.0 if t == '1.0' else (lambda a, b: env[a]['rgba'.index(b[i] if len(b) > 1 else b)])(*t.split('.'))
                    r = v if r is None else R(f32(r * v))
                return u8(half(r))
            q = [val(colour, i) for i in range(3)] + [val(alpha, 0)]; out.append(q[2] | q[1] << 8 | q[0] << 16 | q[3] << 24)
    return out


def layout(d):
    """capfac.c's options from metal2vulkan's description of a pipeline"""
    t = d['desc']; v = []
    for loc, f, off in re.findall(r'VertexAttribute \{ location: (\d+), binding: 0, format: VK_FORMAT_(\w+), offset: (\d+)', t): v.append('%s:%s:%s' % (loc, off, {'R32G32B32A32_SFLOAT': '4f', 'R32G32_SFLOAT': '2f', 'R16G16B16A16_SFLOAT': '4h'}[f]))
    r = {a: (int(b), int(b) + int(c)) for a, b, c in re.findall(r'stages: VK_SHADER_STAGE_(\w+)_BIT, offset: (\d+), size: (\d+)', t[:t.index('vertex_input')])}
    p = t[t.index(' push: ['):t.index('reaches_command_buffers')]; F, tex, smp = [], 0, 0
    for st, part in re.findall(r'PushPlacement \{ stage: (\w+), fields: \[(.*?)\], push_range', p):
        for kind, body, off in re.findall(r'PlacedField \{ field: (\w+)(.*?), loc: Push \{ offset: (\d+)', part):
            if kind == 'SlotGuestBase':
                c, n = re.search(r'class: (\w+), index: (\d+)', body).groups()
                if c == 'Buffer': F.append('%s:%s:%s' % (off, st[0].lower(), n))
                elif c == 'Texture': tex += 1; F.append('%s:t:%d' % (off, tex))
                elif c == 'Sampler': F.append('%s:s:1' % off)
                else: raise SystemExit('field ' + body)
            elif kind == 'ConstexprSampler': F.append('%s:c:2' % off)
            else: raise SystemExit('refused: field %s (a colour read in place needs another harness)' % kind)
    f = r.get('FRAGMENT', (0, 0)); return 'va=%s vpe=%d fpb=%d fpe=%d push=%s' % (','.join(v), r['VERTEX'][1], f[0], f[1], ','.join(F)), F


def twin(shape, F):
    sid, name, bl, colour, alpha, fac = shape; at = {(k, int(n)): int(o) for o, k, n in (x.split(':') for x in F)}; L = []; one = lambda k: 'layout(offset = %d) %s %s;' % (at[k], 'uint' if k[0] == 'c' else 'uvec2', '%s%d' % k)
    fr = sorted((k for k in at if k[0] != 'v'), key=lambda k: at[k]); push = 'layout(push_constant) uniform PC { %s } p;' % ' '.join(map(one, fr)) if fr else ''
    has_s = ('t', 1) in at; has_c = colour is not None and 'col' in colour + alpha or name == 'dithercol'; v = []
    if has_s: v.append('layout(location = 0) noperspective in vec2 uv;')
    if has_c: v.append('layout(location = %d) noperspective in vec4 col;' % has_s)
    if ('f', 1) in at: L.append('float h = unpackHalf2x16(word(p.f1, 148u)).x;')
    uv = 'clamp(uv, uintBitsToFloat(uvec2(word(p.f1, 192u), word(p.f1, 196u))), uintBitsToFloat(uvec2(word(p.f1, 200u), word(p.f1, 204u))))' if name in ('rgb1c', 'ditherc') else 'uv'
    if has_s: L.append('precise vec4 s = texture(sampler2D(tex[p.t1.x], smp[p.s1.x]), %s, uintBitsToFloat(word(p.f2, 0u)));' % uv)
    if colour is None:
        if name == 'dithercol': L.append('s = col * s;')
        L += ['float k = unpackHalf2x16(word(p.f5, 0u)).x, m = unpackHalf2x16(word(p.f1, 148u)).y;', 'precise vec4 z = texture(sampler2D(tex[p.t2.x], smp[p.c2]), vec2(uvec2(gl_FragCoord.xy)) / 32.0, 0.0) - 0.5;', 'precise vec3 c = z.rgb * k * s.a + s.rgb;',
              'precise float a = clamp((s.a > 0.0 && s.a < 1.0 ? z.a * k : 0.0) + s.a, 0.0, 1.0);', 'float l = any(greaterThan(abs(s.rgb), vec3(s.a))) ? uintBitsToFloat(0x7f800000u) : a;', 'c = min(c, vec3(l * m)) * h;', 'o = vec4(c, a);']
    else: L += ['precise vec3 c = %s;' % colour, 'precise float a = %s;' % alpha, 'o = vec4(c, a);']
    return TWIN % dict(push=push, vary='\n'.join(v), body='\n'.join('  ' + x for x in L))


README = '''capfac (prepared 2026-12-23, NOT run). iOS's UI fragment shaders that multiply by a half factor (function constant 42 on, as in the recording; off in every live pass so
far), as metal2vulkan's modules through the VENDOR's driver, over all 256 values of a texel; beside each our own GLSL of the same formula, in the same harness. By pvr/tools/genfac.py.
%(n)d jobs (%(va)d keep the programs, va; the others the picture alone). iOS must be off. No submit of ours: the vendor's driver sends them, one draw of 32 quads into 256x32 each.
THE FOLDER HOLDS iOS CODE (push/tex/i_*/*.spv) AND, AFTER THE RUN, VENDOR CODE: never into git.

What for: metal2vulkan's module rounds the texel to half and every product again; our programs compute in f32 and round once. Does the vendor's compiler keep those roundings?
Frozen: pred.json, pred.txt: every pixel of rows 0-15 by both models. At 0.9214 texels 108, 146 and 172 of s.aaa * h differ if the roundings are kept. Factors 0.25, 0.5 and 1 cannot
tell the two apart. The controls c_* have constant 42 off, as iOS runs today: c_aaa, c_rgb, c_col, c_id differ nowhere; c_cola and c_colrgb (colour x sample) differ in 77 and 120
pixels if the roundings are kept. The controls' vendor programs must be the ones iOS's live passes hold: that says the modules are made as the running iOS has them.
Tried on the Mac (KosmicKrisp): 236 of 236 PASS, and iOS's modules give the first model's picture in every pixel of every job that has a prediction. There the twin is off our model
by its last step: that driver writes f32 to the target, the phone's vendor converts to half first, as our programs do. So on the phone "twin off ours" must be 0.
Not in here: the colour matrix, which reads its target in place and needs another harness.

Must show: every job RESULT PASS, exit 0 (the draw went through; what it shows is judged offline).
After the run:  python3 pvr/tools/genfac.py --score CAPDIR
Run:
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd %(dir)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py %(dir)s --phone /data/local/tmp/smeltcapfac
with the lock, PHONE-STOP and iOS check of AGENTS.md around it.
'''


def main():
    if len(sys.argv) != 2 or sys.argv[1].startswith('-'): print(__doc__); return 2
    import gencapmix as M; out = os.path.abspath(sys.argv[1]); d = out
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    while d != '/':
        if os.path.exists(os.path.join(d, '.git')): print('refused: %s lies in a repository' % out); return 1
        d = os.path.dirname(d)
    D = json.load(open(DESC)); lines, preds, pj, bad = [], [], {}, 0
    for s in SHAPES:
        sid, name, bl, colour, alpha, fac = s; args, F = layout(D[sid]); att = len([1 for x in D[sid]['job'][9].split(';')])
        for k in 'it':
            t = '%s/push/tex/%s_%s' % (out, k, name); os.makedirs(t); m = '%s/vcomp/all/out/p%03d.VK_SHADER_STAGE_%%s_BIT.spv' % (P, D[sid]['n']); shutil.copy(m % 'VERTEX', t + '/tri.vert.spv')
            if k == 'i': shutil.copy(m % 'FRAGMENT', t + '/tri.frag.spv')
            else: open(t + '/tri.frag', 'w').write(twin(s, F)); bad += M.glslc(t + '/tri.frag', 'frag')
        for fn, h in (FACTORS if fac else [('', 0x3c00)]):
            # slot 1: the factor and, for the dither, its limit; the clamp's corners; slot 5: the dither's strength
            mem = ['1:148:%04x003c' % (h >> 8 | (h & 255) << 8), '1:192:00000000000000000000803f0000803f']
            if 'dither' in name: mem.append('5:0:0024')
            for clr in ('00000000', '40203080') if bl and (h == 0x3b5f or not fac) else ('00000000',):
                n = name + ('_' + fn if fn else '') + ('_over' if clr != '00000000' else '')
                for k in 'it': lines.append('%s_%s %s name=%s_%s %s att=%d blend=%d clr=%s mem=%s dir=tex/%s_%s' % (k, n, 'va' if (h == 0x3b5f or not fac) and clr == '00000000' else 'plain', k, n, args, att, bl, clr, ','.join(mem), k, name))
                if colour and clr == '00000000':
                    a, b = model(colour, alpha, bits(h), True), model(colour, alpha, bits(h), False); diff = [i for i in range(len(a)) if a[i] != b[i]]
                    pj[n] = dict(module=a, ours=b); row0 = [i for i in diff if i < W]
                    preds.append('%s: %d of 4096 pixels differ if the module\'s roundings are kept, 0 if not%s' % (n, len(diff), '; texels %s in row 0' % row0 if row0 else ''))
                else: preds.append('%s: no prediction' % n)
    bad += M.tool('capfac.c', os.path.join(out, 'push', 'captri')); M.finish(out, lines, preds, 'capfac graphics')
    json.dump(pj, open(out + '/pred.json', 'w')); open(out + '/jobs.txt', 'w').write('# capfac (pvr/tools/genfac.py)\n' + ''.join(x + '\n' for x in lines))
    with open(out + '/pred.sha256', 'w') as f:
        for x in ('pred.txt', 'pred.json'): f.write('%s  %s\n' % (hashlib.sha256(open(out + '/' + x, 'rb').read()).hexdigest(), x))
    va = sum(' va ' in x for x in lines); open(out + '/README.txt', 'w').write(README % dict(n=len(lines), va=va, dir=out)); print('%d jobs, %d failures' % (len(lines), bad)); return 1 if bad else 0


README2 = '''capfac3 (prepared 2026-12-23, NOT run). The control of capfac2 that failed, made good. capfac2's modules were translated for a device without 16-bit arithmetic (metal2vulkan's
runtime-floor profile), so they round with OpQuantizeToF16; the phone has shaderFloat16, and the running iDroid asks the device. Here the same shaders in both forms metal2vulkan has for such a device:
  n_*  converted to 16 bits and back (shaderFloat16 alone)        k_*  16-bit instructions under the float controls (RTE, signed zeros, denormals, independence ALL)
%(n)d jobs, each keeps the vendor's program; the factor is 0.9214, blending over 0. iOS must be off. No submit of ours: the vendor's driver sends them, one draw of 32 quads each.
THE FOLDER HOLDS iOS CODE (push/tex/*/*.spv) AND, AFTER THE RUN, VENDOR CODE: never into git.

THE BAR, fixed before the run: a form is the running iOS's only if its vendor programs are those of iOS's live passes word for word in ALL shaders of which one is known (%(live)s).
If neither is, the package says nothing about the running iOS, and I say so. If both are the same, the question does not matter.
Expected (pred.txt): aaa, col and cola round once (our arithmetic), colrgb rounds colour x texel and then the product (from the live pass both4 bad-1). The others are open.

Must show: every job RESULT PASS, exit 0.
After the run:  python3 pvr/tools/genfac.py --score2 CAPDIR
Run:
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd %(dir)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py %(dir)s --phone /data/local/tmp/smeltcapfac
with the lock, PHONE-STOP and iOS check of AGENTS.md around it.
'''
# our name of a shader -> the pipeline id of iOS's live passes whose vendor program is known (learn4work/shmap.py)
LIVE = dict(c_aaa='58a1c3', c_rgb='26ab8d', c_col='55b50c', c_cola='40ff82', c_colrgb='bf9623', c_id='9baacf', aaa='75c2cb', col='f97c01', cola='0148e7')


def staged(name, colour, alpha, h, how):
    """rows 0-15 with every product rounded to half, the texel not (how = products), or one rounding at the end (once)"""
    if how == 'once': return model(colour, alpha, h, False)
    out = []
    for y in range(16):
        c = [bits(v) for v in COL[y % 8]]
        for x in range(W):
            env = {'s': [f32(v / 255) for v in texel(x, y)], 'col': c}
            def val(e, i):
                r = None
                for t in e.split(' * '):
                    v = h if t == 'h' else 1.0 if t == '1.0' else (lambda a, b: env[a]['rgba'.index(b[i] if len(b) > 1 else b)])(*t.split('.'))
                    r = v if r is None else half(f32(r * v))
                return u8(half(r))
            q = [val(colour, i) for i in range(3)] + [val(alpha, 0)]; out.append(q[2] | q[1] << 8 | q[0] << 16 | q[3] << 24)
    return out


def forms(out):
    import gencapmix as M; out = os.path.abspath(out); d = out; F = os.path.dirname(DESC)
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    while d != '/':
        if os.path.exists(os.path.join(d, '.git')): print('refused: %s lies in a repository' % out); return 1
        d = os.path.dirname(d)
    D = json.load(open(DESC)); lines, preds, pj, bad = [], [], {}, 0
    for s in SHAPES:
        sid, name, bl, colour, alpha, fac = s; args, _ = layout(D[sid]); att = len(D[sid]['job'][9].split(';'))
        for k, form in (('n', 'conv'), ('k', 'ctrl')):
            t = '%s/push/tex/%s_%s' % (out, k, name); os.makedirs(t)
            for a, b in (('VERTEX', 'vert'), ('FRAGMENT', 'frag')): shutil.copy('%s/%s/%s.VK_SHADER_STAGE_%s_BIT.spv' % (F, form, sid, a), '%s/tri.%s.spv' % (t, b))
            mem = ['1:148:5f3b003c', '1:192:00000000000000000000803f0000803f'] + (['5:0:0024'] if 'dither' in name else [])
            lines.append('%s_%s va name=%s_%s %s att=%d blend=%d clr=00000000 mem=%s dir=tex/%s_%s' % (k, name, k, name, args, att, bl, ','.join(mem), k, name))
        if colour:
            pj[name] = dict(once=staged(name, colour, alpha, bits(0x3b5f), 'once'), products=staged(name, colour, alpha, bits(0x3b5f), 'products'), module=model(colour, alpha, bits(0x3b5f), True))
            n = [sum(a != b for a, b in zip(pj[name]['once'], pj[name][x])) for x in ('products', 'module')]
            e = {'aaa': 'once', 'col': 'once', 'cola': 'once', 'c_aaa': 'once', 'c_rgb': 'once', 'c_id': 'once', 'c_col': 'once', 'colrgb': 'products'}.get(name, 'open')
            preds.append('%s: expected %s; from "once" the picture differs in %d pixels if the products are rounded, in %d if the texel is too' % (name, e, n[0], n[1]))
        else: preds.append('%s: open' % name)
    preds.append('programs: one form is word for word the live one in all of ' + ', '.join(sorted(LIVE)))
    bad += M.tool('capfac.c', os.path.join(out, 'push', 'captri')); M.finish(out, lines, preds, 'capfac3 graphics')
    json.dump(pj, open(out + '/pred.json', 'w')); open(out + '/jobs.txt', 'w').write('# capfac3 (pvr/tools/genfac.py --forms)\n' + ''.join(x + '\n' for x in lines))
    with open(out + '/pred.sha256', 'w') as f:
        for x in ('pred.txt', 'pred.json'): f.write('%s  %s\n' % (hashlib.sha256(open(out + '/' + x, 'rb').read()).hexdigest(), x))
    open(out + '/README.txt', 'w').write(README2 % dict(n=len(lines), live=', '.join(sorted(LIVE)), dir=out)); print('%d jobs, %d failures' % (len(lines), bad)); return 1 if bad else 0


def score2(out):
    """LIVEMAP (pickle of learn4work/shmap.py): pipeline id -> {program words: [pipeline, runs, (entry, temporaries, words)]}"""
    import pickle, frag_fields as FF
    pj = json.load(open(out + '/pred.json')); L = pickle.load(open(os.environ.get('LIVEMAP', P + '/learn4work/shmap.pkl'), 'rb')); ours = lambda runs: all(x.startswith(('own', 'both', 'vert')) for x in runs)
    def program(n):
        B = FF.load_dump('%s/out/%s.va.ta3d' % (out, n)); e = FF.words(B, 0xed00000d10, 4); d = FF.words(B, 0xda00000000 + ((e[0] & 0x7fffffff) << 4), 2); a = 0xe000000000 + (d[0] << 2); w = []
        while 0x8000031c not in w and len(w) < 4096: w += FF.words(B, a + 4 * len(w), 16) or [0x8000031c]
        return w[:w.index(0x8000031c) + 1], d[1]
    for s in SHAPES:
        n = s[1]; line = '%-10s' % n; P2 = {}
        for k in 'nk':
            try: w, t = program(k + '_' + n); p = struct.unpack('<8192I', open('%s/out/%s_%s.bgra' % (out, k, n), 'rb').read())
            except Exception as e: line += ' | %s: missing (%s)' % (k, e); continue
            P2[k] = (w, p); line += ' | %s: %d words' % (k, len(w))
            if n in pj: line += ', off once/products/module %s' % '/'.join(str(sum(a != b for a, b in zip(p, pj[n][m]))) for m in ('once', 'products', 'module'))
            if n in LIVE:
                live = [list(x) for x, q in L[LIVE[n]].items() if not ours(q[1])]
                line += ', LIVE word for word' if w in live else ', NOT the live program (%s words%s)' % (','.join(str(len(x)) for x in live), ''.join('; %d words differ' % sum(a != b for a, b in zip(x, w)) for x in live if len(x) == len(w)))
        if len(P2) == 2: line += ' | the two forms: programs %s, pictures %s' % ('the same' if P2['n'][0] == P2['k'][0] else 'differ', 'the same' if P2['n'][1] == P2['k'][1] else 'differ')
        print(line)
    return 0


README3 = '''live1 (written by pvr/tools/genfac.py --live, NOT run). %(n)d jobs, one draw of 32 quads each, sent by the vendor's driver; no submit of ours; iOS must be off.
Every fragment and vertex module here is, byte for byte, one the running iDroid handed to the vendor's driver (run own7, M2V_DUMP_SPIRV) or, for the %(m)d shaders own7 did
not use, the same translation with the same device setting: shaderFloat16 and nullDescriptor. capfac2 and capfac3 lacked the second.
  v_*  drawn as iDroid does it: the features its runtime enables, dynamic rendering      w_*  as capfac3 drew: a render pass, five features
THE FOLDER HOLDS iOS CODE (push/tex/*/*.spv) AND, AFTER THE RUN, VENDOR CODE: never into git.

THE BAR, frozen (pred.txt, pred.json, pred.sha256):
  A. the harness. The vendor's fragment program of every v_ job is the live one of the UI cache, word for word, no bit left out. %(k)d shaders, each at its live blending.
     All %(k)d: my harness is the running iOS as far as the vendor's fragment compiler goes, and later questions about iOS's fragment shaders can be asked without iOS.
     Some: only for those, and I name the others. None: nothing is said about iOS. The w_ jobs are not part of the bar; they tell whether features and rendering matter.
  B. the rounding models. Counted only for a shader that passed A: the picture is the model's in all 4,096 pixels of rows 0 to 15.
       once      one rounding, at the output            products  colour x texel rounded to half, then the factor
       z         the dither: noise - 0.5 rounded to half, all else f32
     pred.txt says how many pixels the wrong model would have off. One pixel off the expected model: that model is wrong for that shader, and its shape stays refused.
     v_dithercol has no model: its picture is kept and not judged.
  A and B together do not make a shape ours: our own program for it still has to be compiled, captured and drawn.
Every job must say RESULT PASS; v_ jobs print "LIVE features" and fail by themselves if one is missing.
Run:
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd %(d)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py %(d)s --phone /data/local/tmp/smeltlive1
Afterwards:  python3 pvr/tools/genfac.py --score3 %(d)s
'''
UNTILE = lambda w: w[:-2] + [w[-2] & ~(3 << 18)] + w[-1:]            # a program without the two tile bits of its write
wsha = lambda w: hashlib.sha256(b''.join(x.to_bytes(4, 'little') for x in w)).hexdigest()


def live(out):
    """LIVEMAP2: pickle of the UI cache (learn4work/uipl.py): pipeline id -> {the vendor's words: {p: the pipeline}}; modules: FACDESC's folder /lp/f16_null; spirv-live"""
    import gencapmix as M, glob, pickle; sys.path.insert(0, os.path.join(HERE, 'learn')); import gen10f
    out = os.path.abspath(out); d = out; F = os.path.dirname(DESC) + '/lp/f16_null'; D = json.load(open(DESC)); U = pickle.load(open(os.environ.get('LIVEMAP2', P + '/learn4work/uipl.pkl'), 'rb'))
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    while d != '/':
        if os.path.exists(os.path.join(d, '.git')): print('refused: %s lies in a repository' % out); return 1
        d = os.path.dirname(d)
    have = {hashlib.sha256(open(f, 'rb').read()).hexdigest() for f in glob.glob(P + '/spirv-live/*/*.spv')}; lines, preds, pj, mine, made = [], [], {}, set(), set()
    def job(kind, s, h=0x3b5f, q=0x2400, tag=''):
        sid, name, bl, colour, alpha, fac = s; j = D[sid]['job']; c = [(int(a), int(b), v) for a, b, v in (x.split(':') for x in j[6].split(','))]; want = '15;%s;' % ('1,5,1,5,0,0' if bl else 'off')
        L = [list(w) for v in U.values() for w, e in v.items() if (e['p']['name'], e['p']['consts'], e['p']['hash']) == (j[5], c, j[4]) and e['p']['c0'].split(';', 1)[1].startswith(want)]
        if not L: return
        t = '%s/push/tex/%s' % (out, name)
        if name not in made:
            os.makedirs(t); made.add(name)
            for a, b in (('VERTEX', 'vert'), ('FRAGMENT', 'frag')): shutil.copy('%s/%s.VK_SHADER_STAGE_%s_BIT.spv' % (F, sid, a), '%s/tri.%s.spv' % (t, b))
            if any(hashlib.sha256(open('%s/tri.%s.spv' % (t, b), 'rb').read()).hexdigest() not in have for b in ('vert', 'frag')): mine.add(name)
        n = '%s_%s%s' % (kind, name, tag); mem = ['1:148:%s003c' % h.to_bytes(2, 'little').hex(), '1:192:00000000000000000000803f0000803f'] + (['5:0:' + q.to_bytes(2, 'little').hex()] if 'dither' in name else [])
        lines.append('%s va name=%s live=%d %s att=3 blend=%d clr=00000000 mem=%s dir=tex/%s' % (n, n, kind == 'v', layout(D[sid])[0], bl, ','.join(mem), name))
        e = dict(live=sorted({wsha(w) for w in L}), untiled=sorted({wsha(UNTILE(w)) for w in L}), words=sorted({len(w) for w in L}), expected=None)
        if colour:
            e.update(once=staged(name, colour, alpha, bits(h), 'once'), products=staged(name, colour, alpha, bits(h), 'products'), expected='products' if name == 'colrgb' else 'once')
            for k in ('once', 'products'): assert len(e[k]) == 4096
        elif name != 'dithercol':
            e.update(once=gen10f.modelled('dither', bits(h), bits(q), 1.0, False, 'once'), z=gen10f.modelled('dither', bits(h), bits(q), 1.0, False, 'twin'), expected='z')
        o = [k for k in ('once', 'products', 'z') if k in e and k != e['expected']]; pj[n] = e
        preds.append('%s: %s; %s' % (n, 'the live program, word for word (%s words)' % '/'.join(map(str, e['words'])) if kind == 'v' else 'no bar for the program', 'model %s, which differs from %s' % (e['expected'], ', '.join('%s in %d pixels' % (k, sum(a != b for a, b in zip(e[k], e[e['expected']]))) for k in o)) if e['expected'] else 'no model'))
    for kind in 'vw':
        for s in SHAPES: job(kind, s)
    for s in SHAPES:
        if s[1] == 'colrgb': job('v', s, h=0x3a00, tag='_h075'); job('v', s, h=0x3e00, tag='_h15')
        if s[1] in ('dither', 'ditherc'): job('v', s, q=0x3c00, tag='_q1')
    if M.tool('capfac.c', os.path.join(out, 'push', 'captri')): return 1
    M.finish(out, lines, preds, 'live1 graphics'); json.dump(pj, open(out + '/pred.json', 'w'))
    with open(out + '/pred.sha256', 'w') as f:
        for x in ('pred.txt', 'pred.json'): f.write('%s  %s\n' % (hashlib.sha256(open(out + '/' + x, 'rb').read()).hexdigest(), x))
    open(out + '/README.txt', 'w').write(README3 % dict(n=len(lines), m=len(mine), k=len(made), d='$PVRSP/' + os.path.relpath(out, P))); print(len(lines), 'jobs,', len(made), 'shaders, not among own7\'s modules:', sorted(mine)); return 0


def score3(out):
    import frag_fields as FF
    for l in open(out + '/pred.sha256'):
        h, x = l.split()
        if hashlib.sha256(open(out + '/' + x, 'rb').read()).hexdigest() != h: raise SystemExit(x + ' changed after it was frozen')
    pj = json.load(open(out + '/pred.json')); A, B = {}, {}
    for n, e in pj.items():
        try:
            D = FF.load_dump('%s/out/%s.va.ta3d' % (out, n)); q = FF.words(D, 0xed00000d10, 4); d = FF.words(D, 0xda00000000 + ((q[0] & 0x7fffffff) << 4), 2); a = 0xe000000000 + (d[0] << 2); w = []
            while 0x8000031c not in w and len(w) < 4096: w += FF.words(D, a + 4 * len(w), 16) or [0x8000031c]
            w = w[:w.index(0x8000031c) + 1]; p = struct.unpack('<8192I', open('%s/out/%s.bgra' % (out, n), 'rb').read())
        except Exception as x: print('%-14s missing (%s)' % (n, x)); A[n] = False; continue
        A[n] = wsha(w) in e['live']; t = 'LIVE word for word' if A[n] else 'the live one but for its tile bits' if wsha(UNTILE(w)) in e['untiled'] else 'NOT the live program (%d words, live %s)' % (len(w), '/'.join(map(str, e['words'])))
        if e['expected']: off = {k: sum(x != y for x, y in zip(p, e[k])) for k in ('once', 'products', 'z') if k in e}; B[n] = not off[e['expected']]; t += '; off %s, expected %s%s' % (', '.join('%s %d' % x for x in off.items()), e['expected'], '' if A[n] else ' (not counted)')
        print('%-14s %3d words  %s' % (n, len(w), t))
    v = [n for n in A if n[0] == 'v']; print('A: %d of %d v_ jobs have the live program; of the w_ jobs %d of %d' % (sum(A[n] for n in v), len(v), sum(A[n] for n in A if n[0] == 'w'), len(A) - len(v)))
    c = [n for n in v if A[n] and n in B]; print('B: %d of %d counted pictures are the expected model\'s; wrong: %s' % (sum(B[n] for n in c), len(c), [n for n in c if not B[n]] or 'none')); return 0


def drawn(out):
    """the fragment functions whose picture (n form) is that of one rounding (the 4,096 pixels that have a model): library | name | constants, for learn/judge.py"""
    pj = json.load(open(out + '/pred.json')); D = json.load(open(DESC)); L = []
    for s in SHAPES:
        if s[1] not in pj: continue
        p = struct.unpack('<8192I', open('%s/out/n_%s.bgra' % (out, s[1]), 'rb').read())
        if len(pj[s[1]]['once']) == 4096 and list(p[:4096]) == list(pj[s[1]]['once']): j = D[s[0]]['job']; L.append('%s|%s|%s' % (j[4], j[5], j[6]))
    print('\n'.join(sorted(set(L)))); return 0


def score(out, v=False):
    pj = json.load(open(out + '/pred.json')); names = [x.split()[0][2:] for x in open(out + '/jobs.txt') if x.startswith('i_')]; pic = lambda n: struct.unpack('<%dI' % (W * H), open('%s/out/%s.bgra' % (out, n), 'rb').read())
    far = lambda a, b: max(abs((a >> 8 * i & 255) - (b >> 8 * i & 255)) for i in range(4))
    for n in names:
        try: i, t = pic('i_' + n), pic('t_' + n)
        except OSError as e: print('%-18s missing: %s' % (n, e)); continue
        d = [k for k in range(W * H) if i[k] != t[k]]; one = 'rows 0-15 %4d, rows 16-31 %4d differ, at most %d' % (sum(k < 4096 for k in d), sum(k >= 4096 for k in d), max([far(i[k], t[k]) for k in d] or [0]))
        if n in pj:
            m, o = pj[n]['module'], pj[n]['ours']; say = [sum(i[k] != q[k] for k in range(4096)) for q in (m, o)] + [sum(t[k] != o[k] for k in range(4096))]
            one += ' | iOS\'s is off the module\'s model in %d, off ours in %d; twin off ours in %d' % tuple(say)
        print('%-18s iOS against twin: %s%s' % (n, one, ' | texels of row 0: %s' % [k for k in d if k < W][:12] if any(k < W for k in d) else ''))
    return 0


if __name__ == '__main__' and len(sys.argv) == 3 and sys.argv[1] in ('--live', '--score3'): sys.exit(live(sys.argv[2]) if sys.argv[1] == '--live' else score3(os.path.abspath(sys.argv[2])))
if __name__ == '__main__' and len(sys.argv) == 3 and sys.argv[1] == '--drawn': sys.exit(drawn(os.path.abspath(sys.argv[2])))
if __name__ == '__main__' and len(sys.argv) == 3 and sys.argv[1] in ('--forms', '--score2'): sys.exit(forms(sys.argv[2]) if sys.argv[1] == '--forms' else score2(os.path.abspath(sys.argv[2])))
if __name__ == '__main__': sys.exit(score(os.path.abspath(sys.argv[2]), '-v' in sys.argv) if len(sys.argv) > 2 and sys.argv[1] == '--score' else main())
