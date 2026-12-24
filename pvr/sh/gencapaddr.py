#!/usr/bin/env python3
"""Capture package capaddr: loads from memory at an address that the shader is given as numbers, and with them iOS's edr_scale (e450fc, 1.38 % of run1's binds) in our own GLSL. Compile only.
usage: gencapaddr.py OUTDIR      writes the package       gencapaddr.py tests      the reader's tests       gencapaddr.py read OUTDIR      the bar of pred.txt
 b_N      one look-up in a table of halves; in front of the table's address the block has N floats that are used too, so the address lies in another register each time
 e_k ..   edr_scale: x = h(a c / max(alpha, e)); y = h(b T1[x]); out = h(((noise - .5) m + T2[y]) alpha), m 0 on black. All it is given lies in ONE block of floats and addresses: no table's descriptor, no halves,
          so nothing is left for a program that runs once a draw. k, v, a: how a rounding is asked for, as in capnext. f_: the two addresses exchanged in the block; g_: the addresses in front, the floats behind"""
import inspect, glob, hashlib, os, random, struct, subprocess, sys                            # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import gencapcopy as cc, gencapnext as gn
P = os.environ['PVRSP']; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); BEFORE = (0, 1, 2, 3, 5, 6, 8, 11, 14, 17, 21, 26, 30, 35)
HEAD = '''#version 450
#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require
#extension GL_EXT_shader_16bit_storage : require
#extension GL_EXT_buffer_reference : require
#extension GL_EXT_buffer_reference_uvec2 : require
layout(buffer_reference, std430, buffer_reference_align = 2) readonly buffer Table { float16_t v[]; };
layout(set = 0, binding = 0) uniform sampler2D t;
layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput c0;
layout(std140, set = 0, binding = 3) uniform U {
%s} u;
layout(location = 0) noperspective in vec2 uv;
layout(location = 1) noperspective in vec4 col;
layout(location = 0) out vec4 o;
float p1(float x) { return unpackHalf2x16(packHalf2x16(vec2(x, 0.0))).x; }
vec3 p3(vec3 x) { return vec3(unpackHalf2x16(packHalf2x16(x.xy)), p1(x.z)); }
uint at(float x) { return (packHalf2x16(vec2(x, 0.0)) & 0xffffu) >> 1; }
vec3 look(uvec2 a, vec3 c) { Table g = Table(a); return vec3(float(g.v[at(c.r)]), float(g.v[at(c.g)]), float(g.v[at(c.b)])); }
void main() {
%s}
'''
ORDER = {'e': ('a', 'b', 'm', 'e', 'one', 'two'), 'f': ('a', 'b', 'm', 'e', 'two', 'one'), 'g': ('one', 'two', 'a', 'b', 'm', 'e')}


def block(names):
    """the members of the block, one behind the other, an address at a multiple of 8 -> (GLSL, {name: byte})"""
    b, s, at = 0, '', {}
    for n in names:
        two = n in ('one', 'two', 'at'); b = (b + 7) // 8 * 8 if two else b; s += '  layout(offset = %d) %s %s;\n' % (b, 'uvec2' if two else 'float', n); at[n] = b; b += 8 if two else 4
    return s, at


def shaders():
    L = []; d = '  vec4 d = subpassLoad(c0);\n'
    for n in BEFORE:
        k = ['k%d' % i for i in range(n)]; L.append(dict(name='b_%d' % n, frag=HEAD % (block(k + ['at'])[0], d + '  o = vec4(float(Table(u.at).v[at(d.r)]), %s, d.b, d.a);\n' % (' + '.join('u.' + x for x in k) or 'd.g')), why='where the address stands'))
    for w in 'efg':
        for st in 'kva':
            one = {'k': 'p1(%s)', 'v': 'float(float16_t(%s))', 'a': 'float16_t(%s)'}[st]; three = {'k': 'p3(%s)', 'v': 'vec3(f16vec3(%s))', 'a': 'f16vec3(%s)'}[st]; H = lambda x: three % x
            m = d + '  bool black = d.r == 0.0 && d.g == 0.0 && d.b == 0.0;\n  vec3 x = vec3(%s);\n  vec3 y = vec3(%s);\n' % (H('u.a * d.rgb / max(d.a, u.e)'), H('u.b * look(u.one, x)'))
            m += '  float m = black ? 0.0 : u.m;\n  vec3 n = texture(t, gl_FragCoord.xy * 0.03125).rgb;\n  o = vec4(vec3(%s), d.a);\n' % H('((n - 0.5) * m + look(u.two, y)) * d.a'); L.append(dict(name='%s_%s' % (w, st), frag=HEAD % (block(ORDER[w])[0], m), why='edr_scale'))
    for x in L: x.update(masks='f00 addr=1', vert3=cc.VERT)
    return L


# ---- the reader ----
def given(p):
    """({shared register: byte of the block}, the registers that any transfer fills, the word of the program that runs once a draw or 0), of the uniform buffer at binding 3. A draw's data for the fragment side: place (2 words),
    control, control, place; and so on until a control word with bit 31; then, at an even word, that program's start. Held against wordcheck.py's registers, capture by capture"""
    import frag_fields as FF, wordcheck
    B = FF.load_dump(p); d = FF.words(B, 0xda00000000 + wordcheck.state(B)[7][0], 28); has = FF.words(B, 0x8000020c00, 20); base = has[4] | has[5] << 32; L, i = [], 0
    while not L or not L[-1][1] >> 31:
        L.append((d[i:i + 2], d[i + 2]))
        if not L[-1][1] >> 31: L.append((d[i + 4:i + 6], d[i + 3]))
        i += 6 if len(L) % 2 == 0 else 4
    mine = [(c >> 13 & 0xfff, c & 0xfff) for _, c in L]                                       # wordcheck.py leaves out those of more than 64 words
    if [x for x in mine if x[1] <= 64] != [tuple(x) for x in wordcheck.capture(p)['dma']][:sum(x[1] <= 64 for x in mine)]: raise ValueError('the transfers are not read')
    at, every = {}, {}
    for a, c in L:
        for k in range(c & 0xfff):
            b = (a[0] | (a[1] & 0xff) << 32) + 4 * k; every[(c >> 13 & 0xfff) + k] = b
            if base <= b < base + 256: at[(c >> 13 & 0xfff) + k] = b - base
    return at, every, d[i] if d[i + 1] != 0x80 else 0


def fits(progs, regs):
    """progs: programs as lists of groups; regs: the register that each should have in it -> {(group, word, bit): j}: the bits that are the register's bit j in every program, of the groups that stand at the same distance
    from the tile's mark or the program's end and have the same length in all; a bit of the register that never changes is left out"""
    n = min(len(p) for p in progs); out = {}; every = [j for j in range(7) if len({r >> j & 1 for r in regs}) == 2]
    for i in range(-n, 0):
        g = [p[i] for p in progs]
        if len({len(x) for x in g}) != 1: continue
        for w in range(len(g[0])):
            for b in range(32):
                bits = [x[w] >> b & 1 for x in g]
                for j in every:
                    if bits == [r >> j & 1 for r in regs]: out.setdefault((i, w, b), []).append(j)
    return out, every


def tests():
    """made-up programs with a register scattered into one group: the reader must find it, and none where there is none"""
    rnd = random.Random(5); ok = []
    for case in range(40):
        regs = [n + 2 * (n % 2) + 7 for n in BEFORE]; places = rnd.sample([(w, b) for w in range(3) for b in range(31)], 7); G = [[tuple(rnd.getrandbits(31) for _ in range(3)) for _ in range(12)] for _ in range(1)][0]; progs = []
        for r in regs:
            q = [list(g) for g in G]
            for j, (w, b) in enumerate(places): q[6][w] = q[6][w] & ~(1 << b) | (r >> j & 1) << b
            q[3][0] = rnd.getrandbits(31); progs.append([tuple(g) for g in q])
        F, every = fits(progs, regs); mine = {(k[1], k[2]): v for k, v in F.items() if k[0] == -6}; ok.append(all(j in mine.get(places[j], []) for j in every) and len(mine) == len(every)); wrong = regs[1:] + regs[:1]; ok.append(not any(k[0] == -6 for k in fits(progs, wrong)[0]))
    print('TESTS PASSED: %d made-up cases, the bits found and no others in that group, and none for registers that are not the ones' % len(ok) if all(ok) else 'NOT PASSED'); return not all(ok)


PRED = """Frozen before the run.
CONTROL: ctl_all has, word for word, the program capmat's `all` has. If not, nothing is said.
WHAT FOR: iOS's edr_scale looks halves up in two tables in memory. capnext's forms have the second table's address, and the constants as f32, from a program that runs once a draw, which is not decoded, and their whole-number groups
  cannot be given other registers. Here every number and both addresses come as words of one block, so a program of ours could be given all it reads by one transfer.
WHAT IS ASKED:
  1. Do the block's own transfers bring the address (b_*), and all floats and both addresses (e_*, f_*, g_*), and is there NO program that runs once a draw? Asked of each. A program that stands there all the same is a no for that shader.
  2. Where does the register of the address stand in a program? Over the %(n)d shaders b_N the address's register (it is where the block's transfer puts it) must be found again, bit for bit, in one group. DECODED if each of its bits that
     changes is one bit of that group in all of them and no other bit of the group follows it; if several fit, or none, it is not, and is said so.
  3. The same place in e_, f_, g_ of one style must hold the registers of both addresses as their blocks have them. If 2 fails, 3 is not asked, and a program of ours keeps the registers it was captured with.
  4. Is one of e_k, e_v, e_a iOS's calculation? By gencapnext.py's readers, whose results are given as they are: the second one was written after captures were seen. Not decided here: a picture beside iOS's program decides.
EXPECTED: 1 yes; 2 found in the group that adds the index to the address, or in the first of two; 3 yes.
THE READER: %(reader)s
%(tests)s
"""
README = '''capaddr (written by pvr/sh/gencapaddr.py, NOT run). Own GLSL, %(n)d fragment programs with a small vertex program, one job.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in neither push/captri nor push/captri_fstop (checked at build).
What for: iOS's edr_scale, 1.38 %% of run1's binds: loads from memory at an address the shader is given.
New against capnext: the feature bufferDeviceAddress (iDroid's shaders use it on this phone). The addresses are zeros and nothing is loaded, for nothing runs. Without the feature a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=%(n)d bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/capaddr --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/capaddr && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/capaddr --phone /data/local/tmp/smeltcapaddr
Time: about %(sec)d s.
After the run:  grep -l "OWN masks" out/*.out | wc -l  must print %(n)d
'''


def main(d):
    r = subprocess.run([sys.executable, os.path.abspath(__file__), 'tests'], capture_output=True, text=True); assert r.returncode == 0, r.stdout + r.stderr
    cc.keep(); L = [dict(cc.S[0])] + shaders(); cc.shaders = lambda: L; cc.README = README; cc.PRED = PRED % dict(n=len(BEFORE), tests=r.stdout.strip(), reader=sha(os.path.abspath(__file__)) + '  gencapaddr.py'); cc.main(d)


def read(d):
    import symrun as s, learn
    t = open(d + '/pred.txt').read()
    if open(d + '/pred.sha256').read().split()[0] != sha(d + '/pred.txt') or sha(os.path.abspath(__file__)) not in t: raise SystemExit('pred.txt or the reader is not the frozen one')
    out = d + '/out/%s.va.ta3d'; ctl = gn.dump(out % 'ctl_all') == [x for g in learn.program(P + '/capmat/out/all.va.ta3d') for x in g]; print('CONTROL word for word: %s' % ctl)
    if not ctl: print('NOTHING IS SAID'); return 1
    progs, regs = [], []
    for n in ['b_%d' % k for k in BEFORE] + [w + '_' + st for st in 'kva' for w in 'efg']:
        at, every, once = given(out % n); G = [g for g in s.m.groups(gn.dump(out % n))]; G = G[:G.index(s.m.END)]; names = block(['k%d' % i for i in range(int(n[2:]))] + ['at'])[1] if n[0] == 'b' else block(ORDER[n[0]])[1]
        where = {k: sorted(r for r, b in at.items() if b == v) for k, v in names.items() if n[0] != 'b' or k == 'at'}; print('%-5s %3d words, the block at %s; other registers filled: %s; once a draw: %s' % (n, sum(map(len, G)) + 1, where, sorted(set(every) - set(at)), '%#x' % once if once else 'NO program'))
        if n[0] == 'b' and len(where['at']) == 1: progs.append(G); regs.append(where['at'][0])
    if len(set(regs)) < 3: print('2. the address has %d registers: not decoded' % len(set(regs))); return 0
    F, every = fits(progs, regs); print('2. registers %s; the bits of it that change: %s' % (regs, every))
    for i in sorted({k[0] for k in F}): print('   group %d from the end: %s' % (i, {'word %d bit %d' % k[1:]: v for k, v in sorted(F.items()) if k[0] == i}))
    return 0


if __name__ == '__main__':
    A = sys.argv[1:]
    if A == ['tests']: sys.exit(tests())
    if len(A) == 2 and A[0] == 'read': sys.exit(read(os.path.abspath(A[1])))
    if len(A) != 1 or A[0] == 'read': raise SystemExit(__doc__)
    sys.exit(main(A[0]))
