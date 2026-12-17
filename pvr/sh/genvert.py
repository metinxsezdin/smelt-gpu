#!/usr/bin/env python3
"""Vertex shader variants of tri.vert / tri_vb.vert, one open question each (see pvr/VERTEX-NOTES.md, "Batch V1").

usage: genvert.py OUTDIR [--spv] [--list] | --score
    writes OUTDIR/<name>/{tri.vert | tri_vb.vert, tri.frag} (+ .spv with --spv, host glslc from tools/paths.py)
    and prints, per variant: priority, captri arguments, what captri must be able to do, the question and the
    predicted change. --list prints the table only.

Each variant is ONE captri run in "va" mode (vadump_gfx), dir=OUTDIR/<name>, colour=c3965a21. Only the vertex shader
changes (and, for varyings, a fragment shader that outputs the varying, so the pixel word stays checkable). Compare per
run with `tools/vtx.py show`: the vertex USC program (0xe000249480 in the baseline), the vertex PDS code at 0xda0001da80
and its data block at 0xda0001f000, the shared program, the VDM words 20-26, and the state block. The vendor compiler
runs on the phone inside captri; host glslc only makes SPIR-V.
Priority 1 = needed for our own vertex program in rawtri (M1); 2 = needed soon after (varyings, vertex formats);
3 = useful, can wait.
"""
import os, shutil, subprocess, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tools'))

PC = 'layout(push_constant) uniform P { vec2 v[3]; int n; } p;\n'
VB = 'layout(location = 0) in vec2 pos;\n'
FRAG_BASE = ('#version 450\nlayout(push_constant) uniform P { layout(offset = 32) vec4 c; } p;\n'
             'layout(location = 0) out vec4 o;\nvoid main() { o = p.c; }\n')
# fragment shader for varying variants: output the varying (the vertex shader writes the colour c3965a21 as floats)
FRAG_VARY = ('#version 450\nlayout(location = 0) %sin vec4 v;\nlayout(location = 0) out vec4 o;\nvoid main() { o = v; }\n')
COL = 'vec4(33.0/255.0, 90.0/255.0, 150.0/255.0, 195.0/255.0)'
BASE_TRI = ('int t = gl_VertexIndex / 3; vec2 c = p.v[gl_VertexIndex % 3];\n'
            '  float y = ((c.y + 1.0) * 0.5 + float(t)) / float(p.n) * 2.0 - 1.0;\n')

# name: (prio, vb?, declarations, body, frag (None = base, 'smooth'/'flat' = varying), captri needs, question, prediction)
V = {
 # --- output groups: the 4 one-word 3a/ba groups of the vb program (component x source) ---
 'v00_vb': (1, 1, VB, 'gl_Position = vec4(pos, 0.5, 1.0);', None, 'vb=1',
            'repeat of r09 in va mode (GPU addresses of the vb program, buffer 0x8000372000)',
            'identical to r09: 4 groups ba544481 3a484481 3a2d4081 ba352082 + 1c030080; PDS 00400195 fc002832'),
 'v01_yx': (1, 1, VB, 'gl_Position = vec4(pos.yx, 0.5, 1.0);', None, 'vb=1 (picture mirrored: FAIL expected, read the map)',
            'which bits of the x/y output groups are the source',
            'only the source bits of the two groups that read the attribute change (swap); PDS/data unchanged'),
 'v02_zw': (1, 1, VB, 'gl_Position = vec4(pos, 0.25, 1.0);', None, 'vb=1',
            'literal 0.5 -> 0.25: code or data?',
            'code identical; only the shared literal word at cb+0x100 changes (3f000000 -> 3e800000)'),
 'v03_w1z': (1, 1, VB, 'gl_Position = vec4(pos, 1.0, 1.0);', None, 'vb=1, depth unaffected (no depth buffer)',
            'one literal used twice: does the z group read the same shared register as w',
            'one literal word (1.0) in the shared DMA (bsize 1); z and w groups read the same source'),
 'v04_z0': (1, 1, VB, 'gl_Position = vec4(pos, 0.0, 1.0);', None, 'vb=1',
            'immediate 0.0: a special source (no literal)?',
            'shared DMA 1 word (1.0); z group uses a source value not seen yet'),
 'v05_xx': (1, 1, VB, 'gl_Position = vec4(pos.x, pos.x * 0.5 + 0.25, 0.5, 1.0);', None, 'vb=1',
            'float mad in a vertex program next to output groups',
            'one fmad-like group before the y output group; output group of y reads a temp instead of the attribute'),
 'v06_ord': (1, 1, VB, 'gl_Position = vec4(pos, 0.5, 1.0).wzyx;', None, 'vb=1 (nothing drawn expected: w = x)',
            'output index field: same sources, other output slots',
            'the same 4 source fields, permuted output bits; or a reordered group list'),
 # --- vertex fetch (PDS word 00400195, data {stride, base, 0x18, ctrl}) ---
 'v07_vec3': (1, 1, 'layout(location = 0) in vec3 pos;\n', 'gl_Position = vec4(pos.xy, pos.z, 1.0);', None,
              'NEW captri option: vertex format R32G32B32_SFLOAT, stride 12, z = 0.5 in the buffer',
              'ctrl bsize and stride fields', 'data[0] = 12, ctrl 0x80000003, data[4] = 0x24; code word 00400195 unchanged'),
 'v08_vec4': (2, 1, 'layout(location = 0) in vec4 pos;\n', 'gl_Position = pos;', None,
              'NEW captri option: R32G32B32A32, stride 16, z 0.5 w 1.0 in the buffer',
              'bsize 4, and the output groups reading 4 attribute registers', 'ctrl 0x80000004, stride 16, no shared literal DMA'),
 'v09_loc1': (2, 1, 'layout(location = 1) in vec2 pos;\n', 'gl_Position = vec4(pos, 0.5, 1.0);', None,
              'NEW captri option: attribute location 1', 'does the location reach the PDS/USC words',
              'identical to v00 (location only renames the input)'),
 'v10_off8': (1, 1, VB, 'gl_Position = vec4(pos, 0.5, 1.0);', None,
              'NEW captri option: stride 16, attribute offset 8 (positions at +8 of each record)',
              'where the attribute offset goes', 'base data[2:3] = buffer + 8 (no new field), stride 16; code identical'),
 'v11_two': (1, 1, VB + 'layout(location = 1) in vec2 off;\n', 'gl_Position = vec4(pos + off, 0.5, 1.0);', None,
             'NEW captri option: 2nd attribute (vec2, offset 8, stride 16, zeros)',
             'second fetch: another 00400195-like word, its operand slots and ao',
             'two fetch words; second ctrl ao 2 (0x80004002); fadd groups before output'),
 'v12_bind2': (2, 1, VB + 'layout(location = 1) in vec2 off;\n', 'gl_Position = vec4(pos + off, 0.5, 1.0);', None,
               'NEW captri option: 2nd attribute from a 2nd binding (own buffer of zeros)',
               'two bases: one stride/base/size/ctrl set per binding', 'two fetch words with different base q-fields'),
 'v13_inst': (2, 1, VB, 'gl_Position = vec4(pos, 0.5, 1.0);', None,
              'NEW captri option: binding input rate INSTANCE (one vec2 per instance; instanceCount 1)',
              'index field of the fetch word (vertex id vs instance id)',
              'fetch word field 11-18 changes 0 -> 2 (preloaded word 1 = instance id) [guess]'),
 # --- built-ins in the non-vb program ---
 'v14_vid': (1, 0, '', 'gl_Position = vec4(float(gl_VertexIndex) - 1.0, 0.0, 0.5, 1.0);', None,
             'pos is irrelevant (degenerate: nothing drawn, FAIL expected)',
             'vertex index -> float: which USC register holds it (DOUTW ctrl 0x80000001: ao 0, "upper")',
             'PDS f0002301 fc00281a unchanged; a short program: int->float group reading the DOUTW target, output groups'),
 'v15_iid': (1, 0, PC, BASE_TRI.replace('gl_VertexIndex / 3', 'gl_InstanceIndex') +
             '  gl_Position = vec4(c.x, y, 0.5, 1.0);', None, 'base (instanceCount 1)',
             'gl_InstanceIndex: other DOUTW bsize/ao, or a second DOUTW',
             'DOUTW ctrl 0x80000001 -> 0x80000002 (ALL64: vertex+instance) or a second dout.W [guess]'),
 'v16_vonly': (1, 0, PC, 'gl_Position = vec4(p.v[gl_VertexIndex % 3], 0.5, 1.0);', None, 'base',
               'base program without the band arithmetic: index, modulo, indexed push-constant read',
               'shorter USC program, same PDS; literal block without 0x55555556 if %3 stays, else changes'),
 'v17_k': (1, 0, 'const vec2 k[3] = vec2[](vec2(-0.5,0.5), vec2(0.5,0.5), vec2(0.0,-0.5));\n',
           'gl_Position = vec4(k[gl_VertexIndex], 0.5, 1.0);', None, 'base (no push constant used)',
           'indexed constant table: in shared literals, or selects in code',
           'no push-constant DMA (shared program changes: DOUTD list without cb+0); literal words in cb+0x100'),
 'v18_const': (1, 0, '', 'gl_Position = vec4(0.0, 0.0, 0.5, 1.0);', None, 'base (nothing drawn: FAIL expected)',
               'smallest vertex program: no fetch, no index, no push constants',
               'no dout.W (code = one DOUTU end cc); shared program DOUTD-only or absent (stream words 0-6?)'),
 'v19_pc': (1, 0, 'layout(push_constant) uniform P { vec4 a; vec4 b; vec4 c; } p;\n',
            'gl_Position = gl_VertexIndex == 0 ? p.a : (gl_VertexIndex == 1 ? p.b : p.c);', None,
            'NEW captri option: 3 vec4 push constants (48 bytes) = the 3 positions; the fragment colour range must move to offset 48 (tri.frag too), else it overlaps',
            'push constants of 12 words: ao / bsize of the shared DMA; select groups',
            'shared DOUTD bsize 12 (0x1000200c, ao 1); no 0x55555556 literal'),
 # --- temps / the DOUTU bit 33 ---
 'v20_tmp': (1, 1, VB, 'vec2 a = pos * pos.yx + pos; gl_Position = vec4(a * 0.5 + pos * 0.5, 0.5, 1.0);', None,
             'vb=1 (picture changes: read the map)',
             'DOUTU hi word: 0 in vb, 2 in base. Temps (bits 33+ as a temp count) or sample rate?',
             'if temps: hi 0 -> 2 (or more) with temp-using ALU groups; if not: stays 0'),
 'v21_tmp8': (2, 1, VB, 'vec4 a = vec4(pos, pos.yx); vec4 b = a * a.wzyx + a.yxwz; vec4 c = b * b + a;\n'
              '  gl_Position = vec4(pos + (c.xy - c.zw) * 0.0, 0.5, 1.0);', None, 'vb=1',
              'more temps: does the hi word grow (2 -> 4 -> 6)', 'hi word larger than in v20 if it counts temps'),
 # --- varyings (fragment shader outputs the varying; pixel stays c3965a21) ---
 'v22_vary': (1, 1, VB + 'layout(location = 0) out vec4 v;\n', 'v = %s; gl_Position = vec4(pos, 0.5, 1.0);' % COL,
              'smooth', 'vb=1, colour=c3965a21',
              'one smooth vec4 varying: its output groups, VDM 21/26 and state words (output count), frag PDS (DOUTI?)',
              '4 more output groups with output index 4-7; VDM w21 0x04027e00 / w26 0x00200080 change; frag PDS gets an iterator word'),
 'v23_flat': (1, 1, VB + 'layout(location = 0) flat out vec4 v;\n', 'v = %s; gl_Position = vec4(pos, 0.5, 1.0);' % COL,
              'flat', 'vb=1, colour=c3965a21', 'flat vs smooth: which word holds the shade model',
              'same vertex code as v22; one fragment-side word differs (state block / PDS iterator)'),
 'v24_v2': (2, 1, VB + 'layout(location = 0) out vec2 v;\n', 'v = vec2(33.0/255.0, 90.0/255.0); gl_Position = vec4(pos, 0.5, 1.0);',
            'vec2', 'vb=1, colour=ff005a21 (B 0, A 1 from the frag)', 'vec2 varying: output count 2', 'output count field +2 instead of +4'),
 'v25_two': (2, 1, VB + 'layout(location = 0) out vec4 v;\nlayout(location = 1) out vec4 w;\n',
             'v = %s; w = vec4(0.0); gl_Position = vec4(pos, 0.5, 1.0);' % COL, 'two', 'vb=1, colour=c3965a21',
             'two varyings: location -> output index', 'output groups 4-7 and 8-11'),
 'v26_attr': (1, 1, VB + 'layout(location = 0) out vec4 v;\n', 'v = vec4(pos * 0.5 + 0.5, 0.25, 1.0); gl_Position = vec4(pos, 0.5, 1.0);',
              'smooth', 'vb=1 (colour varies across the triangle: read the map, no single word)',
              'an interpolated varying that really varies: fragment iterator', 'like v22 plus fmad groups'),
 # --- order of the program / end ---
 'v27_psize': (3, 1, VB, 'gl_Position = vec4(pos, 0.5, 1.0); gl_PointSize = 1.0;', None, 'vb=1',
               'gl_PointSize written for triangles: removed by the compiler?', 'identical to v00 (or one extra output group)'),
 'v28_clip': (3, 1, VB, 'gl_Position = vec4(pos, 0.5, 1.0); gl_ClipDistance[0] = 1.0;', None, 'vb=1',
              'clip distance output: one more output slot', 'one extra output group, VDM output count +1'),
 'v29_w2': (2, 1, VB, 'gl_Position = vec4(pos * 2.0, 1.0, 2.0);', None, 'vb=1 (same picture: x/w)',
            'w != 1: any divide in the program (no: hardware), literals 2.0', 'two fmul groups or literal 2.0; no rcp group'),
 'v30_neg': (2, 1, VB, 'gl_Position = vec4(-pos, 0.5, 1.0);', None, 'vb=1 (picture rotated: read the map)',
             'negate as a source modifier of the output group', 'same 4 groups with one more bit set in the x/y groups'),
}

# Scores of the predictions above, written after the 23 captures of 2026-12-17 (cap3/vert); the predictions are unchanged.
# R right, P partly (one claim wrong), W wrong, H right only through a two-way hedge, V void (the variant did not test it).
SCORE = {
 'v00_vb': ('R', 'identical to r09'), 'v01_yx': ('R', 'only the attribute groups change (bit 12)'),
 'v02_zw': ('R', 'code identical, cb+0x100 = 3e800000'), 'v03_w1z': ('R', '90004001, z and w read the same source nibble; bit 7 also moved'),
 'v04_z0': ('W', '0.0 is a literal: 90004002, cb+0x100 = 0, 1.0, code = v00'),
 'v05_xx': ('P', 'two ALU groups (12 + 8 bytes), not one; output reads a temp (right); fetch ctrl 80000001 (pos.y unused)'),
 'v06_ord': ('P', 'literal block reordered (1.0, 0.5) so shared sources renumber; attribute groups stay first, other output bits'),
 'v14_vid': ('R', 'PDS unchanged; cac80340 conversion group, then output groups'),
 'v15_iid': ('H', 'second dout.W (f0002b01, ctrl 80000042), not 80000002'),
 'v16_vonly': ('P', '17 groups and same vertex PDS right; 55555556 kept although %3 stays (the clause said without it); shared PDS changed (no USC task)'),
 'v17_k': ('R', 'no cb+0 DMA; table in the literal block (8 words, ao 4)'),
 'v18_const': ('R', 'fc003012 only; shared DOUTD-only (3 literals); stream w23 bit 22 cleared'),
 'v20_tmp': ('W', 'DOUTU high word stays 0 with temp-using ALU groups'),
 'v21_tmp8': ('V', 'byte-identical to v00: the compiler folded *0.0'),
 'v22_vary': ('P', '8 output groups and iterator words right; VDM w21/w26 unchanged, w20 changes instead'),
 'v23_flat': ('P', 'vertex code = v22 (right); state+0x40 AND the fragment PDS iterator words differ (two places, not one)'),
 'v24_v2': ('R', 'output count 6 (w20 field 12, state+0x3c 06)'), 'v25_two': ('R', '12 output groups'),
 'v26_attr': ('R', 'like v22 plus two ALU groups'), 'v27_psize': ('H', 'one extra output group (second branch)'),
 'v28_clip': ('R', 'one extra output group, count +1 (w20, state+0x3c)'), 'v29_w2': ('R', 'literal 2.0 + two fmul groups, no rcp'),
 'v30_neg': ('W', 'no source modifier: two separate fneg-like ALU groups (bit 44) feed the output groups'),
}


def body_src(vb, decl, body):
    return '#version 450\n' + decl + 'void main() {\n  ' + body + '\n}\n'


def frag_src(kind):
    if kind is None: return FRAG_BASE
    if kind == 'flat': return FRAG_VARY % 'flat '
    if kind == 'vec2':
        return ('#version 450\nlayout(location = 0) in vec2 v;\nlayout(location = 0) out vec4 o;\n'
                'void main() { o = vec4(v, 0.0, 1.0); }\n')
    if kind == 'two':
        return ('#version 450\nlayout(location = 0) in vec4 v;\nlayout(location = 1) in vec4 w;\n'
                'layout(location = 0) out vec4 o;\nvoid main() { o = v + w; }\n')
    return FRAG_VARY % ''


def main():
    a = sys.argv[1:]
    if not a: print(__doc__); return 1
    if a[0] == '--score':
        for n, (k, why) in SCORE.items(): print('%s %-10s %s' % (k, n, why))
        from collections import Counter
        print(' '.join('%s %d' % kv for kv in sorted(Counter(k for k, _ in SCORE.values()).items())), 'of', len(SCORE))
        return 0
    if a[0] == '--list':
        for n, v in V.items(): print('P%d %-10s %s\n   captri: %s\n   predict: %s' % (v[0], n, v[6], v[5], v[7]))
        print('%d variants (P1 %d, P2 %d, P3 %d)' % (len(V), *[sum(1 for v in V.values() if v[0] == k) for k in (1, 2, 3)]))
        return 0
    out = a[0]; spv = '--spv' in a
    glslc = None
    if spv:
        import paths
        glslc = paths.glslc()
    os.makedirs(out, exist_ok=True); bad = 0
    for n, (prio, vb, decl, body, fk, need, q, pred) in V.items():
        d = os.path.join(out, n)
        if os.path.isdir(d): shutil.rmtree(d)
        os.makedirs(d)
        vname = 'tri_vb.vert' if vb else 'tri.vert'
        open(os.path.join(d, vname), 'w').write(body_src(vb, decl, body))
        open(os.path.join(d, 'tri.frag'), 'w').write(frag_src(fk))
        if spv:
            for f, st in ((vname, 'vert'), ('tri.frag', 'frag')):
                r = subprocess.run([glslc, '--target-env=vulkan1.1', '-fshader-stage=' + st, os.path.join(d, f),
                                    '-o', os.path.join(d, f + '.spv')], capture_output=True, text=True)
                if r.returncode: bad += 1; print('COMPILE FAIL', n, f, r.stderr.strip())
            if not vb:   # captri loads tri.vert.spv for vb=0; tri_vb.vert.spv must exist only for vb=1
                pass
        print('P%d %-10s captri dir=%s colour=c3965a21 %s\n   %s\n   predict: %s' % (prio, n, d, need, q, pred))
    print('%d variants written, %d compile failures' % (len(V), bad))
    return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
