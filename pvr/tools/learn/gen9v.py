"""Round 9, vertex programs (package learn9, compile only): own GLSL for the captri harness, no iOS code. `vertex9()` gives learn.py's list of dicts.
Registers, as the compiler of ours fetches them: pos R0-R3 (a corner mask where the shape needs the vertex number: x' = lerp by .xz, y' by .yw), q R4-R7, c (half4) R8-R9.
Uniforms: u at binding 3 (m: 16 words, so, b), u2 at binding 4 (16 words).
 v9_pp_*  the matrix with scaled coordinates and a colour, each operation rounded by itself (`precise`): the twins of w_p*, s_mt, which fuse
 v9_mv_*  the matrix beside coordinates that are only moved, and beside one component of the colour
 v9_bl_*  a rectangle's corner by the mask, through a 2D affine matrix, with a colour (path blit)
 v9_rc_*  the same with both corners transformed first, grown, and the edge's ends in pixels (path rect), one step more per shader
 v9_cu_*  a cubic at two parameters, direction and its reciprocal (path cubic), in steps
 v9_in_*  the blit with the rectangle and the colour per instance: the fetch, with 1 to 4 instances and a first one
 v9_op_*  one operation on temporaries, attributes, uniforms and constants, by operand place: two or three values stay live"""
H = ('#version 450\nlayout(location = 0) in vec4 pos;\nlayout(location = 1) in vec4 q;\nlayout(location = 2) in vec4 c;\nlayout(set = 0, binding = 3) uniform U { mat4 m; vec4 so; vec4 b; } u;\n'
     'layout(set = 0, binding = 4) uniform U2 { vec4 a; vec4 b; vec4 c; vec4 d; } u2;\n')
ARGS = 'vb=1 vcomp=4 vm=1 a2=1 a3=1 ubo=2'
TY = {'uv': 'vec2', 'uw': 'vec2', 'col': 'vec4', 'f': 'float', 'g': 'float', 'h': 'float', 'v': 'vec4'}
WIDE = {'vec2': '%s.xyxy', 'vec4': '%s', 'float': 'vec4(%s)'}
# the matrix, and in the order iOS's functions add it, each step rounded
P = 'gl_Position = u.m * pos;'
PP = 'precise vec4 P = ((u.m[1] * pos.y + u.m[0] * pos.x) + u.m[2] * pos.z) + u.m[3] * pos.w; gl_Position = P;'
A, B = 'uv = q.xy * u2.a.xy + u2.a.zw;', 'uw = q.zw * u2.b.xy + u2.b.zw;'
PA = 'precise vec2 S = q.xy * u2.a.xy + u2.a.zw; uv = S;'
PB = 'precise vec2 T = q.zw * u2.b.xy + u2.b.zw; uw = T;'
C = 'col = c;'


def shader(name, body, why, outs=None, args=''):
    outs = outs or [x for x in TY if any(s.strip().startswith(x + ' =') or ' %s =' % x in s for s in body.replace('\n', ';').split(';'))]
    decl = ''.join('layout(location = %d) noperspective out %s %s;\n' % (k, TY[x], x) for k, x in enumerate(outs))
    frag = '#version 450\n' + decl.replace(' out ', ' in ') + 'layout(location = 0) out vec4 o;\nvoid main() { o = %s; }\n' % (' + '.join(WIDE[TY[x]] % x for x in outs) or 'vec4(0.25, 0.5, 0.75, 1.0)')
    return dict(name='v9_' + name, vert=H + decl + 'void main() {\n  ' + body + '\n}\n', frag=frag, args=ARGS + args, why=why)


def precise(body):
    """every temporary and result rounded by itself"""
    return '\n'.join(('  precise ' + l.strip() if l.strip().split(' ')[0] in ('vec2', 'vec4', 'float') else l) for l in body.split('\n'))


# ---- path shapes
def corner(x0, y0, x1, y1):
    # iOS's functions state this multiply-add as fused
    return 'float x = fma(%s, pos.x, %s * pos.z);\n  float y = fma(%s, pos.y, %s * pos.w);' % (x1, x0, y1, y0)


AFF = 'gl_Position = vec4((%(y)s * u.m[1][0] + u.m[3][0]) + %(x)s * u.m[0][0], (%(y)s * u.m[1][1] + u.m[3][1]) + %(x)s * u.m[0][1], 0.0, 1.0);' % dict(x='x', y='y')
BLIT = corner('q.x', 'q.y', 'q.z', 'q.w') + '\n  ' + AFF
R1 = ('float ax = u.m[3][0] + u.m[0][0] * q.x;\n  float ay = u.m[1][1] * q.y + u.m[3][1];\n  float bx = u.m[3][0] + u.m[0][0] * q.z;\n  float by = u.m[1][1] * q.w + u.m[3][1];')
R2 = R1 + '\n  float lx = min(ax, bx);\n  float hx = max(ax, bx);\n  float ly = min(ay, by);\n  float hy = max(ay, by);'
R3 = R2 + '\n  float gy = ly - u2.a.w;\n  float ey = hy + u2.a.w;'
R4 = R3 + '\n  ' + corner('lx', 'gy', 'hx', 'ey')
R5 = R4 + '\n  float px = (ax * 0.5 + 0.5) * u2.a.x;\n  float py = (1.0 - (ay * 0.5 + 0.5)) * u2.a.y;\n  float rx = (bx * 0.5 + 0.5) * u2.a.x;\n  float ry = (1.0 - (by * 0.5 + 0.5)) * u2.a.y;'
SW = '\n  bool s = ry < py;\n  float sx = s ? rx : px;\n  float sy = s ? ry : py;\n  float tx = s ? px : rx;\n  float ty = s ? py : ry;'
R6 = R5 + SW
R7 = R6 + '\n  float dx = tx - sx;\n  float dy = ty - sy;\n  float l2 = fma(dy, dy, dx * dx);\n  float z = l2 == 0.0 ? -2.0 : 0.0;'
POS0 = '\n  gl_Position = vec4(x, y, 0.0, 1.0);'
RECT = [('1', R1 + '\n  gl_Position = vec4(ax, ay, 0.0, 1.0);\n  uv = vec2(bx, by);'), ('2', R2 + '\n  gl_Position = vec4(lx, ly, 0.0, 1.0);\n  uv = vec2(hx, hy);'), ('3', R3 + '\n  gl_Position = vec4(lx, gy, 0.0, 1.0);\n  uv = vec2(hx, ey);'),
        ('4', R4 + POS0), ('5', R5 + POS0 + '\n  v = vec4(px, py, rx, ry);'), ('6', R6 + POS0 + '\n  v = vec4(sx, sy, tx, ty);'), ('6f', R6 + POS0 + '\n  f = sy + 0.5;\n  g = ty + 0.5;'),
        ('7', R7 + '\n  gl_Position = vec4(x, y, z, 1.0);\n  f = sy + 0.5;\n  g = ty + 0.5;'), ('8', R7 + '\n  gl_Position = vec4(x, y, z, 1.0);\n  f = sy + 0.5;\n  g = ty + 0.5;\n  h = c.x;'),
        # the pieces without the rest before them
        ('swap', 'float px = q.x;\n  float py = q.y;\n  float rx = q.z;\n  float ry = q.w;' + SW + '\n  gl_Position = pos;\n  v = vec4(sx, sy, tx, ty);'),
        ('deg', 'float dx = q.x - q.z;\n  float dy = q.y - q.w;\n  float l2 = fma(dy, dy, dx * dx);\n  gl_Position = vec4(pos.xy, l2 == 0.0 ? -2.0 : 0.0, 1.0);'),
        ('pix', 'gl_Position = pos;\n  v = vec4((q.x * 0.5 + 0.5) * u2.a.x, (1.0 - (q.y * 0.5 + 0.5)) * u2.a.y, (q.z * 0.5 + 0.5) * u2.a.x, (1.0 - (q.w * 0.5 + 0.5)) * u2.a.y);')]
CUB = 'float t0 = q.x;\n  float t1 = q.y;'
ev = lambda p, t: 'vec2 %s = ((u2.a.xy * %s + u2.b.xy) * %s + u2.c.xy) * %s + u2.d.xy;' % (p, t, t, t)
DIR = 'float dx = q.x - q.z;\n  float dy = q.y - q.w;'
CUBIC = [('1', CUB + '\n  ' + ev('e', 't0') + '\n  gl_Position = pos;\n  uv = e;'), ('2', CUB + '\n  ' + ev('e', 't0') + '\n  ' + ev('k', 't1') + '\n  gl_Position = pos;\n  uv = e;\n  uw = k;'),
         ('3', CUB + '\n  ' + ev('e', 't0') + '\n  ' + ev('k', 't1') + '\n  gl_Position = vec4(min(e, k) - u2.a.zw, 0.0, 1.0);\n  uv = max(e, k) + u2.a.zw;'),
         ('div', DIR + '\n  gl_Position = pos;\n  uv = vec2(dx / max(0.00001, dy), 1.0);'), ('abs', DIR + '\n  gl_Position = pos;\n  f = max(0.00001, abs(dx));'),
         ('sgn', DIR + '\n  float s = uintBitsToFloat((floatBitsToUint(dx) & 0x80000000u) | 0x3f800000u);\n  gl_Position = pos;\n  f = dy * s;'),
         ('divs', DIR + '\n  float s = uintBitsToFloat((floatBitsToUint(dx) & 0x80000000u) | 0x3f800000u);\n  gl_Position = pos;\n  uv = vec2(dx / max(0.00001, dy), dy * s / max(0.00001, abs(dx)));'),
         ('idx', 'uint i = uint(gl_InstanceIndex);\n  float t = float(i & 7u) * 0.125;\n  float w = (float(i & 7u) + 1.0) * 0.125;\n  gl_Position = pos;\n  uv = vec2(t, w);')]

# ---- one operation, by the kind of each operand: R temporaries kept live (e, r, t), V attribute, S uniform, K constant
TMP = 'float e = q.x * q.y;\n  float r = q.z + pos.x;\n  float t = q.w * pos.y;'
KIND = {'R': ('e', 'r', 't'), 'V': ('q.x', 'q.y', 'q.z'), 'S': ('u2.a.x', 'u2.b.y', 'u2.c.z'), 'K': ('0.5', '2.0', '0.25')}
OPS = [('add', '%s + %s', 2, 'RR RV RS RK'), ('sub', '%s - %s', 2, 'RR RV VR RS SR RK KR'), ('mul', '%s * %s', 2, 'RR RV RS RK'), ('min', 'min(%s, %s)', 2, 'RR RV RS RK VV VS'), ('max', 'max(%s, %s)', 2, 'RR RV RS RK VV VS'),
       ('fma', 'fma(%s, %s, %s)', 3, 'RRR RRV RVR RSR RRS RSS RVS VVR VSR RRK RKR RKS'), ('nfma', 'fma(-%s, %s, %s)', 3, 'RRR RSR'), ('fnma', 'fma(%s, %s, -%s)', 3, 'RRR RRS'),
       ('lt', '%s < %s ? %s : t', 3, 'RRR RVS RSR RKV'), ('eq', '%s == %s ? %s : t', 3, 'RRR RKS'), ('gt', '%s > %s ? %s : t', 3, 'RRR RSV'), ('ge', '%s >= %s ? %s : t', 3, 'RRR'),
       ('abs', 'abs(%s) + %s', 2, 'RR RV'), ('neg', '-%s * %s', 2, 'RR'), ('rcp', '1.0 / %s', 1, 'R V'), ('div', '%s / %s', 2, 'RR RV RS SR'), ('sqrt', 'sqrt(%s)', 1, 'R V'), ('rsq', 'inversesqrt(%s)', 1, 'R V')]


def vertex9():
    out = []
    add = lambda *a, **k: out.append(shader(*a, **k))
    for n, L in (('p', [PP]), ('p_c', [PP, C]), ('p_a', [PP, PA]), ('p_a_c', [PP, PA, C]), ('p_a_b', [PP, PA, PB]), ('p_a_b_c', [PP, PA, PB, C]), ('m_a', [P, PA]), ('p_u', [PP, A])):
        add('pp_' + n, '\n  '.join(L), 'iOS keeps multiply and add apart; ours fuses them')
    add('mv_p_ab', '\n  '.join([P, 'uv = q.xy;', 'uw = q.zw;']), 'sdf filter: two coordinates moved beside the matrix')
    add('mv_p_a', '\n  '.join([P, 'uv = q.xy;']), 'the same with one'); add('mv_pp_ab', '\n  '.join([PP, 'uv = q.xy;', 'uw = q.zw;']), 'the same, not fused')
    add('mv_p_uv_w', '\n  '.join([P, A, 'f = c.w;']), 'a coordinate and the colour\'s alpha alone'); add('mv_p_w', '\n  '.join([P, 'f = c.w;']), 'the colour\'s alpha alone')
    for n, b in (('c', BLIT + '\n  ' + C), ('n', BLIT), ('f', BLIT + '\n  f = c.x;'), ('lerp', corner('q.x', 'q.y', 'q.z', 'q.w') + POS0), ('aff', 'float x = q.x;\n  float y = q.y;\n  ' + AFF)):
        add('bl_' + n, b, 'path blit'); add('bl_%s_p' % n, precise(b).replace('gl_Position = vec4(', 'precise vec4 P = vec4(').replace('0.0, 1.0);', '0.0, 1.0);\n  gl_Position = P;', 1), 'path blit, not fused')
    for n, b in RECT:
        add('rc_' + n, b, 'path rect, step ' + n)
        if n in ('1', '4', '7', '8', 'pix'): add('rc_%s_p' % n, precise(b), 'path rect, step %s, not fused' % n)
    for n, b in CUBIC:
        add('cu_' + n, b, 'path cubic, ' + n)
        if n in ('1', '3'): add('cu_%s_p' % n, precise(b), 'path cubic, %s, not fused' % n)
    for n, e, k, kinds in OPS:
        for ks in kinds.split():
            # Each operand of a kind takes that kind's next name, so no operand is read twice.
            use, at = [], {}
            for x in ks:
                use.append(KIND[x][at.get(x, 0)]); at[x] = at.get(x, 0) + 1
            add('op_%s_%s' % (n, ks), TMP + '\n  gl_Position = pos;\n  v = vec4(%s, e, r, t);' % (e % tuple(use)), 'operands ' + ks)
    # The fetch side: a mask per vertex, the rest per instance (captri_stop.c, inst=N[,F]); the program must stay the one of v9_bl_*
    for i in ('1', '2', '3', '4', '2,1', '3,1'):
        add('in_c_' + i.replace(',', 'f'), BLIT + '\n  ' + C, 'a rectangle and a colour per instance, instances ' + i, args=' inst=' + i)
    for n, b in (('n', BLIT), ('q', 'gl_Position = pos;\n  v = q;'), ('w', 'gl_Position = pos;\n  v = c;')): add('in_' + n, b, 'fewer attributes per instance', args=' inst=2')
    assert len({x['name'] for x in out}) == len(out)
    return out


if __name__ == '__main__':
    # Compiles every shader with the glslc given: python3 gen9v.py GLSLC OUTDIR
    import os, subprocess, sys
    bad = 0
    for x in vertex9():
        for k in ('vert', 'frag'):
            p = os.path.join(sys.argv[2], x['name'] + '.' + k)
            open(p, 'w').write(x[k])
            r = subprocess.run([sys.argv[1], '--target-env=vulkan1.1', p, '-o', p + '.spv'], capture_output=True, text=True)
            if r.returncode: bad += 1; print(x['name'], k, r.stderr[:300])
    print(len(vertex9()), 'programs,', bad, 'do not compile')
