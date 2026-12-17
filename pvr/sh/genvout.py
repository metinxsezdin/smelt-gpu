#!/usr/bin/env python3
"""Batch cap5: vertex output groups (slot, source, bit 7 and the bits not seen yet). VERTEX-NOTES.md section 10.5.

usage: genvout.py CAPDIR [--push-from DIR] [--list]
    writes CAPDIR/jobs.txt, CAPDIR/push/vout/<name>/{tri_vb.vert,tri.frag}(+.spv, NDK glslc via tools/paths.py),
    CAPDIR/src.json (slot values per run, read by tools/vtxout.py) and CAPDIR/pred.txt (predictions per hypothesis,
    written before any run). --push-from copies captri, vadump_gfx.so, fulllog_gfx.so (default: CAPDIR/../cap4/push).
    Then: sh/runcap.py CAPDIR --list ; on the phone sh/runcap.py CAPDIR ; offline tools/vtxout.py CAPDIR/out.
captri as is (vb=1 options only). Every varying is consumed by the fragment shader (the linker may drop unused ones);
where the varyings are literals the fragment output is their sum (or the floats themselves) = c3965a21, tol=1.

Slot values: 'Ai' = word i of attribute 0 (fetch 1), 'Bi' = word i of attribute 1 (vattr2=2: binding 1, zeros),
float = literal. Hypotheses scored per run (H1 = the decode of section 10.1):
  H1   dst = b7 | b8-9 << 1 | b19 << 3, src = b12-13 | b15 << 2 | b26 << 3, bank b18 (+b14); dst >= 16 / src >= 16 /
       R >= 4: the extra bit is NOT predicted (that is what the run is for), only "one bit outside the known fields,
       the same in every such group".
  H19  bit 19 is not dst bit 3 but follows the source (in v25 the four b19 groups all read S6): distinct-source dst
       8-11 groups have b19 = 0 and some other bit marks dst 8-11.
  H26  bit 26 is not src bit 3 but an end/DMA-region mark: non-last groups reading S8-S15 from the first DMA lack it.
  Pk / Al   scalar and vec2 varyings packed into consecutive slots (Pk) / each location aligned to 4 slots (Al).
  Ps4 / PsN gl_PointSize / clip distance at slot 4 before the varyings (as v27/v28) / after the varyings.
  Ao3 / Ao4 second-binding attribute after a vec3 at R3 (packed) / R4 (aligned to 2 or 4).
"""
import json, os, shutil, struct, subprocess, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tools'))

COL = [33 / 255, 90 / 255, 150 / 255, 195 / 255]
f32 = lambda x: struct.unpack('<f', struct.pack('<f', x))[0]
lit = lambda x: '%.9g' % f32(x) + ('' if '.' in '%.9g' % f32(x) or 'e' in '%.9g' % f32(x) else '.0')


def vec(vals): return 'vec4(%s)' % ', '.join(v if isinstance(v, str) else lit(v) for v in vals)


def sum_to_col(n, base):
    """n vec4 literal vectors, all components distinct (k/128 steps from base), whose sum is COL."""
    vs = []; k = base
    for i in range(n - 1):
        vs.append([k / 128 + j / 128 for j in range(4)]); k += 4
    last = [f32(COL[j] - sum(v[j] for v in vs)) for j in range(4)]
    return vs + [last]


AT = {'A': 'pos', 'B': 'off'}
SW = 'xyzw'


def attr(s): return '%s.%s' % (AT[s[0]], SW[int(s[1])])


def comp(v): return attr(v) if isinstance(v, str) else lit(v)


V = {}   # name: dict(args, decl, body, frag, slots, q)


def add(name, args, decl, body, frag, slots, q, hyp):
    V[name] = dict(args=args, decl=decl, body=body, frag=frag, slots=slots, q=q, hyp=hyp)


VB2 = 'layout(location = 0) in vec2 pos;\n'
VB3 = 'layout(location = 0) in vec3 pos;\n'
VB4 = 'layout(location = 0) in vec4 pos;\n'
OFF = 'layout(location = 1) in vec2 off;\n'
FRAG_SUM = '#version 450\n%slayout(location = 0) out vec4 o;\nvoid main() { o = %s; }\n'


def vary_decl(n, typ='vec4', flat=()):
    return ''.join('layout(location = %d) %sout %s v%d;\n' % (i, 'flat ' if i in flat else '', typ, i) for i in range(n))


def frag_sum(n, typ='vec4', flat=()):
    d = ''.join('layout(location = %d) %sin %s v%d;\n' % (i, 'flat ' if i in flat else '', typ, i) for i in range(n))
    return FRAG_SUM % (d, ' + '.join('v%d' % i for i in range(n)))


# --- 1. permuted gl_Position, all sources distinct attribute words (vcomp=4: z 0.5, w 1.0 in the buffer)
add('o01_v4yx', 'vb=1 vcomp=4', VB4, 'gl_Position = pos.yxzw;', FRAG_SUM % ('', 'vec4(%s)' % ', '.join(lit(c) for c in COL)),
    ['A1', 'A0', 'A2', 'A3'], 'slot vs emission order with 4 distinct R sources; picture = v01 map (mirrored, FAIL)',
    'H1: dst0<R1 dst1<R0 dst2<R2 dst3<R3')
add('o02_v4wzyx', 'vb=1 vcomp=4', VB4, 'gl_Position = pos.wzyx;', FRAG_SUM % ('', 'vec4(%s)' % ', '.join(lit(c) for c in COL)),
    ['A3', 'A2', 'A1', 'A0'], 'reversed slots, distinct R sources; nothing drawn (w = x)', 'H1: dst0<R3 dst1<R2 dst2<R1 dst3<R0')
# --- 2. literal z/w with the varying written after gl_Position (emission / literal order)
vs = sum_to_col(1, 0)
add('o03_zw_after', 'vb=1', VB2 + vary_decl(1), 'gl_Position = vec4(pos, 0.375, 1.0); v0 = %s;' % vec(vs[0]), frag_sum(1),
    ['A0', 'A1', .375, 1.] + vs[0], 'varying after gl_Position in the source: literal order and emission order',
    'H1: dst2<S(0.375) dst3<S(1.0), dst4-7 the colour words; emission order free')
# --- 3. 1-4 vec4 varyings, every component a distinct literal (sum = colour)
for n in (1, 2, 3, 4):
    vs = sum_to_col(n, 8 * n)
    body = ' '.join('v%d = %s;' % (i, vec(v)) for i, v in enumerate(vs)) + ' gl_Position = vec4(pos, 0.5, 1.0);'
    add('o0%d_n%d' % (3 + n, n), 'vb=1 tol=1', VB2 + vary_decl(n), body, frag_sum(n),
        ['A0', 'A1', .5, 1.] + sum(vs, []), '%d vec4 varyings, %d distinct literals (S2..S%d)' % (n, 4 * n + 2, 4 * n + 3),
        {1: 'H1: dst4-7, no b19', 2: 'H1: dst8-11 b19=1 with 4 distinct S (H19: b19=0 there)',
         3: 'H1: dst8-15 b19=1; non-last groups reading S8-S13 carry b26 (H26: they do not)',
         4: 'H1: dst16-19 carry one new bit (dst bit 4, not predicted); S16-S17 one new bit (src bit 4)'}[n])
vs = sum_to_col(4, 40)
body = ' '.join('v%d = %s;' % (i, vec(vs[i])) for i in (3, 2, 1, 0)) + ' gl_Position = vec4(pos, 0.5, 1.0);'
add('o08_n4rev', 'vb=1 tol=1', VB2 + vary_decl(4), body, frag_sum(4), ['A0', 'A1', .5, 1.] + sum(vs, []),
    '4 varyings written in reverse source order: dst follows the location, not the source order',
    'H1: same dst->value map as o07 shape (dst = 4 + 4*location + component)')
# --- 4. scalar and vec2 varyings: packing
for n in (1, 2, 3, 4):
    fv = [COL[i] for i in range(n)]
    body = ' '.join('v%d = %s;' % (i, lit(fv[i])) for i in range(n)) + ' gl_Position = vec4(pos, 0.5, 1.0);'
    o = 'vec4(%s)' % ', '.join(('v%d' % i) if i < n else lit(COL[i]) for i in range(4))
    d = ''.join('layout(location = %d) in float v%d;\n' % (i, i) for i in range(n))
    add('o%02d_f%d' % (8 + n, n), 'vb=1 tol=1', VB2 + vary_decl(n, 'float'), body, FRAG_SUM % (d, o),
        ['A0', 'A1', .5, 1.] + fv, '%d float varyings (locations 0..%d)' % (n, n - 1),
        'Pk: dst 4..%d; Al: dst %s' % (3 + n, ' '.join(str(4 + 4 * i) for i in range(n))))
add('o13_vec2x2', 'vb=1 tol=1', VB2 + vary_decl(2, 'vec2'),
    'v0 = vec2(%s, %s); v1 = vec2(%s, %s); gl_Position = vec4(pos, 0.5, 1.0);' % tuple(lit(c) for c in COL),
    FRAG_SUM % ('layout(location = 0) in vec2 v0;\nlayout(location = 1) in vec2 v1;\n', 'vec4(v0, v1)'),
    ['A0', 'A1', .5, 1.] + COL, 'two vec2 varyings', 'Pk: dst 4,5,6,7; Al: dst 4,5,8,9')
# --- 5. unified-store registers above R3: second binding
vs = sum_to_col(1, 64)
add('o14_v4b2', 'vb=1 vcomp=4 vattr2=2 tol=1', VB4 + OFF + vary_decl(1),
    'v0 = vec4(off.y, off.x, 0.0, 0.0) + %s; gl_Position = pos;' % vec(vs[0]), frag_sum(1),
    ['A0', 'A1', 'A2', 'A3', None, None, None, None], 'vec4 + second binding: off at R4/R5 (read by ALU adds here)',
    'H1: fetch 2 ao 4; gl_Position dst0-3 < R0-R3 direct')
add('o15_v4b2dir', 'vb=1 vcomp=4 vattr2=2', VB4 + OFF + vary_decl(1),
    'v0 = vec4(off.y, off.x, pos.w, pos.z); gl_Position = pos;', frag_sum(1),
    ['A0', 'A1', 'A2', 'A3', 'B1', 'B0', 'A3', 'A2'], 'R4/R5 read directly by output groups (picture: colour (0,0,1,.5): FAIL)',
    'H1: dst4<R5 dst5<R4: src 5 = b12 + b15, 4 = b15 (bank 1, b14 as for R0-R3)')
add('o16_v3b2', 'vb=1 vcomp=3 vattr2=2', VB3 + OFF + vary_decl(1),
    'v0 = vec4(off, pos.z, 1.0); gl_Position = vec4(pos.xy, 0.5, 1.0);', frag_sum(1),
    ['A0', 'A1', .5, 1., 'B0', 'B1', 'A2', 1.], 'second attribute after a vec3: R3 or R4 (picture FAIL: colour (0,0,.5,1))',
    'Ao3: dst4<R3 dst5<R4 (fetch 2 ao 3); Ao4: dst4<R4 dst5<R5 (ao 4)')
# --- 6. point size / clip distance with a varying
vs = sum_to_col(1, 80)
add('o17_psize_v', 'vb=1 tol=1', VB2 + vary_decl(1),
    'v0 = %s; gl_Position = vec4(pos, 0.5, 1.0); gl_PointSize = 3.0;' % vec(vs[0]), frag_sum(1),
    ['A0', 'A1', .5, 1.] + vs[0], 'gl_PointSize and a varying: slot order (point size may be dropped for triangles)',
    'Ps4: psize dst4 (S of 3.0), varying dst5-8; PsN: varying dst4-7, psize dst8')
add('o18_clip_v', 'vb=1 tol=1', VB2 + vary_decl(1),
    'v0 = %s; gl_Position = vec4(pos, 0.5, 1.0); gl_ClipDistance[0] = 0.75;' % vec(vs[0]), frag_sum(1),
    ['A0', 'A1', .5, 1.] + vs[0], 'clip distance and a varying', 'Ps4: clip dst4, varying dst5-8; PsN: varying dst4-7, clip dst8')
# --- 7. mixed sources and repeated literals
vs = sum_to_col(1, 96)
add('o19_mix', 'vb=1 tol=1', VB2 + vary_decl(1),
    'v0 = %s; gl_Position = vec4(pos.y, pos.x, 0.625, 1.0);' % vec(vs[0]), frag_sum(1),
    ['A1', 'A0', .625, 1.] + vs[0], 'swapped x/y, distinct z literal, a varying (picture: v01 map, FAIL)',
    'H1: dst0<R1 dst1<R0 dst2<S(0.625)')
add('o20_dup', 'vb=1', VB2 + vary_decl(3),
    'v0 = vec4(0.25); v1 = vec4(0.25); v2 = vec4(%s, %s, %s, %s) - vec4(0.5); gl_Position = vec4(pos, 0.5, 1.0);'
    % tuple(lit(c) for c in COL), frag_sum(3),
    ['A0', 'A1', .5, 1., .25, .25, .25, .25, .25, .25, .25, .25] + [f32(c - .5) for c in COL],
    'one literal read by 8 groups at dst 4-11 (as v25 S6), then distinct ones at dst 12-15',
    'H1: dst8-11 b19=1 also with distinct sources at 12-15; H19: b19 only on the repeated-source groups')
add('o21_flatmix', 'vb=1 tol=1', VB2 + vary_decl(2, flat=(0,)),
    ' '.join('v%d = %s;' % (i, vec(v)) for i, v in enumerate(sum_to_col(2, 112))) + ' gl_Position = vec4(pos, 0.5, 1.0);',
    frag_sum(2, flat=(0,)), ['A0', 'A1', .5, 1.] + sum(sum_to_col(2, 112), []),
    'flat location 0 + smooth location 1: does the shade model reorder slots', 'H1: dst = 4 + 4*location + component either way')
add('o22_n4attr', 'vb=1 vcomp=4 vattr2=2', VB4 + OFF + vary_decl(4),
    'v0 = pos.wzyx; v1 = vec4(off, off); v2 = pos; v3 = vec4(off.y, pos.x, off.x, pos.w); gl_Position = pos;',
    frag_sum(4), ['A0', 'A1', 'A2', 'A3', 'A3', 'A2', 'A1', 'A0', 'B0', 'B1', 'B0', 'B1', 'A0', 'A1', 'A2', 'A3',
                  'B1', 'A0', 'B0', 'A3'],
    'R sources at dst 16-19 (picture varies: FAIL, read the map)', 'H1: dst16-19 new bit (same as o07), sources R0-R5')
add('o00_ctrl', 'vb=1', VB2, 'gl_Position = vec4(pos, 0.5, 1.0);',
    '#version 450\nlayout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\n'
    'layout(location = 0) out vec4 o;\nvoid main() { o = p.c; }\n', ['A0', 'A1', .5, 1.],
    'control: = cap3 v00_vb byte for byte (same captri build, new day)', 'all: identical to v00')


def vert_src(v):
    return '#version 450\n' + v['decl'] + 'void main() {\n  ' + v['body'] + '\n}\n'


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    if '--list' in a:
        for n, v in sorted(V.items()): print('%-12s %-30s %s\n             %s' % (n, v['args'], v['q'], v['hyp']))
        print(len(V), 'runs'); return 0
    cap = os.path.abspath(a[0]); push = os.path.join(cap, 'push')
    src = a[a.index('--push-from') + 1] if '--push-from' in a else os.path.join(os.path.dirname(cap), 'cap4', 'push')
    import paths
    glslc = paths.glslc()
    os.makedirs(os.path.join(push, 'vout'), exist_ok=True)
    for x in ('captri', 'vadump_gfx.so', 'fulllog_gfx.so'):
        if os.path.isfile(os.path.join(src, x)): shutil.copy2(os.path.join(src, x), os.path.join(push, x))
    jobs = ['# cap5 vertex output batch (sh/genvout.py); predictions in pred.txt, written before any run']
    pred = [__doc__, 'Per run: captri args | question | prediction per hypothesis | slot values (dst order)']
    bad = 0; sj = {}
    for n, v in sorted(V.items()):
        d = os.path.join(push, 'vout', n)
        if os.path.isdir(d): shutil.rmtree(d)
        os.makedirs(d)
        open(os.path.join(d, 'tri_vb.vert'), 'w').write(vert_src(v))
        open(os.path.join(d, 'tri.frag'), 'w').write(v['frag'])
        for f, st in (('tri_vb.vert', 'vert'), ('tri.frag', 'frag')):
            r = subprocess.run([glslc, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, f), '-o',
                                os.path.join(d, f + '.spv')], capture_output=True, text=True)
            if r.returncode: bad += 1; print('COMPILE FAIL', n, f, r.stderr.strip())
        jobs.append('%s va %s colour=0xc3965a21 dir=vout/%s' % (n, v['args'], n))
        pred.append('%s | %s | %s\n   %s\n   slots %s' % (n, v['args'], v['q'], v['hyp'],
                    ' '.join('%d=%s' % (i, s if isinstance(s, str) or s is None else '%.6g' % s) for i, s in enumerate(v['slots']))))
        sj[n] = v['slots']
    open(os.path.join(cap, 'jobs.txt'), 'w').write('\n'.join(jobs) + '\n')
    open(os.path.join(cap, 'pred.txt'), 'w').write('\n'.join(pred) + '\n')
    json.dump(sj, open(os.path.join(cap, 'src.json'), 'w'), indent=0)
    print('%d runs written to %s, %d compile failures' % (len(V), cap, bad))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
