"""Round 10: twins. Each shader is our own GLSL that rounds to half exactly where the vendor's live program of an iOS pipeline does (read off the UI cache,
2026-12-23), and nowhere else; the data layout is ours (two or three DMAs, constants as f32). Compile only.

  t10_cs*      half(half(colour) * texel), then times the factor: the pipeline that failed in both4. Also without the factor, and with an f32 colour
  t10_dither*  half(noise - 0.5), all else f32, one rounding at the output; the limit is infinite where a colour lies above its alpha
"""
import gen, gen9f
from gen9f import H, U2, S0, V, TILE

Q = 'layout(std140, set = 0, binding = 3) uniform U {\n' + ''.join('  layout(offset = %d) vec4 %s;\n' % (16 * i, x) for i, x in enumerate('abcdeqr')) + '} u;\n'


def frag10():
    vert, _ = gen.fvert(); out = []
    def new(name, pre, result, decl, args):
        f = H + decl + V + 'layout(location = 0) out vec4 o;\nvoid main() {\n' + ''.join('  %s;\n' % x for x in pre) + '  o = %s;\n}\n' % result
        out.append(dict(name=name, kind='f', fam='f10_' + name.split('_')[1], frag=f, vert3=vert, args='format=bgra8 ' + args, vars={}, attrs={}, held=False, pred=None, twin=None, old=None, why='round 10: twins', target=10))
    HC, FC = ['f16vec4 c = f16vec4(col)'], ['vec4 c = col']; T1 = gen.TEXD + U2 + Q
    for bl in ('', '_bl'):
        A = gen.TARG + ' ' + gen.UARG + (' blend=3' if bl else '') + TILE + ' dyn=1 c0only=1'
        for v, s in (('', S0), ('_cl', 'texture(t, clamp(uv, u.a.xy, u.a.zw), u2.bias)')):
            new('t10_cs%s%s' % (v, bl), HC + ['vec4 s = ' + s, 'f16vec4 p = f16vec4(vec4(c) * s)'], 'vec4(vec3(p.rgb) * u.q.x, p.a)', T1, A)
        new('t10_csn' + bl, HC + ['vec4 s = ' + S0], 'vec4(c) * s', T1, A)
        new('t10_csf' + bl, FC + ['vec4 s = ' + S0, 'f16vec4 p = f16vec4(c * s)'], 'vec4(vec3(p.rgb) * u.q.x, p.a)', T1, A)
        new('t10_csa' + bl, HC + ['float s = %s.a' % S0, 'f16vec4 p = f16vec4(vec4(c) * s)'], 'vec4(vec3(p.rgb) * u.q.x, p.a)', T1, A)
        N = ['f16vec4 z = f16vec4(texture(t1, vec2(uvec2(gl_FragCoord.xy)) / 32.0, 0.0) - 0.5)', 'vec4 zq = vec4(z) * u.q.x', 'vec3 y = zq.rgb * s.a + s.rgb',
             'float a = clamp(s.a + (s.a > 0.0 && s.a < 1.0 ? zq.a : 0.0), 0.0, 1.0)', 'float lim = (any(greaterThan(abs(s.rgb), vec3(s.a))) ? uintBitsToFloat(0x7f800000u) : a) * u.q.y', 'y = min(y, vec3(lim))']
        D = gen.TARG + ' tex2=1 ' + gen.UARG + (' blend=3' if bl else '') + TILE + ' dyn=1 c0only=1'
        for v, s in (('', S0), ('_cl', 'texture(t, clamp(uv, u.a.xy, u.a.zw), u2.bias)')):
            for k, e in (('', 'vec4(y * u.q.z, a)'), ('n', 'vec4(y, a)')): new('t10_dither%s%s%s' % (k, v, bl), ['vec4 s = ' + s] + N, e, gen.TEX2D + U2 + Q, D)
    assert len({x['name'] for x in out}) == len(out)
    return out


if __name__ == '__main__':
    import sys, tempfile
    L = frag10(); d = sys.argv[1] if len(sys.argv) > 1 else tempfile.mkdtemp(); print(len(L), 'shaders; failures:', gen.compile_all(L, d, jobs=2))
