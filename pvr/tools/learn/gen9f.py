"""Round 9, fragment programs (package learn9, compile only): own GLSL for the captri harness, no iOS code. `frag9()` gives learn.py's list of dicts.
Random programs, so that the decoder is scored on programs whose shape nobody has looked at (seed fixed, the same list every time):
 r9f_*  f32          r9h_*  half         r9x_*  both, with conversions   r9p_*  comparisons joined by and / or / not, selects
 r9s_*  one to three textures, computed coordinates                       r9t_*  colour 0 read in place, at iOS's tile words
 r9b_*  blended, every output clamped by the shader or not                r9q_*  reciprocal, square root, division inside
One question each:
 s9_*   what the start words do: every set of used components, f32 and half
 q9_*   reciprocal, square root and their kin alone, by component and register
 p9_*   two and three comparisons joined, each way                        i9_*   integers of the uniforms: bits, conversions, flags
 k9_*   constants: four to a shader, in each operand                      e9_*   shapes iOS's pipelines have today, with our own names and numbers
FIT / HELD: sha256 of the name, first hex digit even = may be read, odd = only scored."""
import hashlib, random, re
import gen
H, U2, S0 = gen.FHEAD, gen.U2, gen.S0
V = 'layout(location = 0) noperspective in vec2 uv;\nlayout(location = 1) noperspective in vec4 col;\n'
UF = 'layout(std140, set = 0, binding = 3) uniform U {\n  layout(offset = 32) vec4 h;\n  layout(offset = 48) vec4 g;\n} u;\n'
UH = 'layout(std140, set = 0, binding = 3) uniform U {\n  layout(offset = 32) f16vec4 h;\n  layout(offset = 40) f16vec4 g;\n} u;\n'
TILE = ' natt=3 attfmts=rgba16f,r32f'
READ = 'layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput ip;\n'
TABLE = ['0.5', '2.0', '0.25', '1.0', '4.0', '0.125', '3.0', '0.1']; OTHER = ['0.3', '1.7', '0.05', '0.9', '0.015625', '0.96875']


def held(name): return int(hashlib.sha256(name.encode()).hexdigest()[0], 16) % 2 == 1


class Rand:
    """statements over a pool of scalars; every one has an operand that varies, so that none moves into the program of the draw"""
    def __init__(self, seed): self.r = random.Random(seed)
    def pick(self, L, k): return self.r.sample(L, k)
    def program(self, n, vary, unif, ty, conds=False, sfu=False, both=False):
        """vary, unif: scalars of type ty. both: each statement is f32 or half by itself -> (statements, vec4 expression)"""
        R, L, kind, pool = self.r, [], {x: ty for x in vary + unif}, list(vary)
        def lit(x, t): return 'float16_t(%s)' % x if t == 'float16_t' else x
        def opd(t, varying=False):
            p = R.random()
            if varying or p < .62: x = R.choice(pool[-5:] if R.random() < .6 else pool)
            elif p < .85: x = R.choice(unif)
            else: return lit(R.choice(TABLE if R.random() < .75 else OTHER), t)
            if kind[x] != t: x = '%s(%s)' % (t, x)
            return R.choice(['-%s', 'abs(%s)']) % x if R.random() < .12 else x
        for i in range(n):
            t = R.choice(['float', 'float16_t']) if both else ty; a, b, c = opd(t, True), opd(t), opd(t); k = lambda x: lit(x, t)
            ops = dict(mul=5, add=4, sub=2, fma=5, min=2, max=2, sat=1, sel=7 if conds else 1.5, fract=.4, floor=.3)
            if sfu: ops.update(rcp=2, sqrt=1.5, rsq=1.5, div=2)
            o = R.choices(list(ops), list(ops.values()))[0]
            if o == 'sel':
                cmp_ = lambda: '%s %s %s' % (opd(t, True), R.choice(['<', '<=', '>', '>=']), opd(t)); q = cmp_()
                for _ in range(R.choice([0, 1, 1, 2]) if conds else 0): q = '(%s) %s %s' % (q, R.choice(['&&', '||']), R.choice(['(%s)', '!(%s)']) % cmp_())
                e = '(%s) ? %s : %s' % (q, a, b)
            else:
                e = {'mul': '%s * %s' % (a, b), 'add': '%s + %s' % (a, b), 'sub': '%s - (%s)' % (a, b), 'fma': '%s * %s + %s' % (a, b, c), 'min': 'min(%s, %s)' % (a, b), 'max': 'max(%s, %s)' % (a, b), 'sat': 'clamp(%s, %s, %s)' % (a, k('0.0'), k('1.0')),
                     'fract': 'fract(%s)' % a, 'floor': 'floor(%s)' % a, 'rcp': '%s / max(abs(%s), %s)' % (k('1.0'), a, k('0.125')), 'div': '%s / max(abs(%s), %s)' % (b, a, k('0.25')), 'sqrt': 'sqrt(abs(%s))' % a, 'rsq': 'inversesqrt(max(abs(%s), %s))' % (a, k('0.125'))}[o]
            L.append('%s r%d = %s' % (t, i, e)); pool.append('r%d' % i); kind['r%d' % i] = t
        return L, 'vec4(%s)' % ', '.join('r%d' % (n - 1 - j) for j in range(4))


def frag9():
    vert, _ = gen.fvert(); out = []; G = Rand(20261223); R, pick, rand = G.r, G.pick, G.program
    def new(name, fam, pre, result, decl=UF, args='ubo=1 ubo2=1 need16=1', head=H):
        f = head + decl + V + 'layout(location = 0) out vec4 o;\nvoid main() {\n' + ''.join('  %s;\n' % x for x in pre) + '  o = %s;\n}\n' % result
        out.append(dict(name=name, kind='f', fam='f9_' + fam, frag=f, vert3=vert, args='format=bgra8 ' + args, vars={}, attrs={}, held=held(name), pred=None, twin=None, old=None, why='round 9: ' + fam, target=9))
    CO, UV, HU, XC = ['col.x', 'col.y', 'col.z', 'col.w'], ['uv.x', 'uv.y'], ['u.h.x', 'u.h.y', 'u.h.z', 'u.h.w', 'u.g.x', 'u.g.y'], ['x.x', 'x.y', 'x.z', 'x.w']; XH = 'f16vec4 x = f16vec4(col)'
    for i in range(150): new('r9f_%03d' % i, 'random', *rand(R.randint(4, 14), pick(CO, R.randint(1, 4)) + pick(UV, R.randint(0, 2)), pick(HU, R.randint(1, 5)), 'float'))
    for i in range(130): L, e = rand(R.randint(4, 14), pick(XC, R.randint(1, 4)), pick(HU, R.randint(1, 5)), 'float16_t'); new('r9h_%03d' % i, 'random', [XH] + L, e, UH)
    for i in range(50): L, e = rand(R.randint(4, 12), pick(XC, R.randint(1, 4)), pick(HU, R.randint(1, 4)), 'float16_t', both=True); new('r9x_%03d' % i, 'random', [XH] + L, e, UH)
    for i in range(80): new('r9p_%03d' % i, 'random', *rand(R.randint(4, 10), pick(CO, R.randint(2, 4)) + pick(UV, R.randint(0, 2)), pick(HU, R.randint(1, 4)), 'float', conds=True))
    for i in range(60): new('r9q_%03d' % i, 'random', *rand(R.randint(4, 10), pick(CO, R.randint(1, 4)) + pick(UV, R.randint(0, 2)), pick(HU, R.randint(1, 4)), 'float', sfu=True))
    TX = [gen.TEXD, gen.TEX2D, gen.TEX3D]; TA = [gen.TARG, gen.TARG + ' tex2=1', gen.TARG + ' tex2=1 ntex=3']
    for i in range(90):
        m = R.choice([1, 1, 2, 3]); P, vs = [], []
        for j in range(m):
            P.append('vec4 s%d = texture(t%s, %s, u2.bias)' % (j, j or '', R.choice(['uv', 'uv', 'uv * u.h.xy', 'uv + u.g.xy', 'col.xy', 'uv * u.h.xy + u.g.xy']))); vs += pick(['s%d.%s' % (j, q) for q in 'xyzw'], R.randint(1, 4))
        L, e = rand(R.randint(4, 12), vs + pick(CO, R.randint(0, 3)), pick(HU, R.randint(1, 4)), 'float'); new('r9s_%03d' % i, 'random', P + L, e, TX[m - 1] + U2 + UF, TA[m - 1] + ' ' + gen.UARG)
    for i in range(70):
        s = R.random() < .4; vs = pick(['d.x', 'd.y', 'd.z', 'd.w'], R.randint(1, 4)) + (pick(['s.x', 's.y', 's.z', 's.w'], R.randint(1, 4)) if s else [])
        L, e = rand(R.randint(4, 12), vs + pick(CO, R.choice([0, 0, 1, 3])), pick(HU, R.randint(1, 4)), 'float')
        new('r9t_%03d' % i, 'random', ['vec4 d = subpassLoad(ip)'] + (['vec4 s = ' + S0] if s else []) + L, e, (gen.TEXD if s else '') + READ + U2 + UF, ((gen.TARG + ' ') if s else '') + gen.UARG + TILE + ' inatt=1 inattk=0 dyn=2 c0only=1')
    for i in range(60):
        L, e = rand(R.randint(4, 10), pick(CO, R.randint(1, 4)) + pick(UV, R.randint(0, 2)), pick(HU, R.randint(1, 4)), 'float'); w = i % 3
        new('r9b_%03d' % i, 'random', L, e if w == 0 else 'clamp(%s, 0.0, 1.0)' % e, UF, 'ubo=1 ubo2=1 need16=1 blend=3' + (TILE + ' dyn=1 c0only=1' if w == 2 else ''))

    # what is used of the inputs, moved to the outputs with one product so that it stays in registers
    for z in ('', 'h'):
        T = 'float16_t' if z else 'float'
        for m in range(1, 16):
            for uvs in ('', 'x', 'xy'):
                c = [q for k, q in enumerate('xyzw') if m >> k & 1]; src = ['%s(%s)' % (T, q) if z else q for q in ['col.' + q for q in c] + ['uv.' + q for q in uvs]]
                if len(src) < 2 or uvs == 'x' and m not in (1, 2, 3, 7, 8, 15): continue
                e = [src[k % len(src)] for k in range(4)] if len(src) <= 4 else src[:2] + [' + '.join(src[2::2]), ' + '.join(src[3::2])]
                new('s9_%s%x%s' % (z or 'f', m, uvs), 'start', ['%s a%d = (%s) * u.h.%s' % (T, k, x, 'xyzw'[k]) for k, x in enumerate(e)], 'vec4(a0, a1, a2, a3)', UH if z else UF)
    for z in ('', 'h'):
        T, src, D, p, one = ('float16_t', XC, UH, [XH], 'float16_t(1.0)') if z else ('float', CO, UF, [], '1.0')
        for n, e in [('rcp', one + ' / %s'), ('sqrt', 'sqrt(%s)'), ('rsq', 'inversesqrt(%s)'), ('div', 'u.h.x / %s')]:
            for i, c in enumerate(src):
                rest = [q for q in src if q != c]
                new('q9_%s%s_%d' % (n, z, i), 'unary', p + ['%s r = %s' % (T, e % c)], 'vec4(r, %s)' % ', '.join(rest), D)                       # to an output
                new('q9_%s%s_%dm' % (n, z, i), 'unary', p + ['%s r = %s' % (T, e % ('(%s * u.h.y + u.h.z)' % c))], 'vec4(r * %s, r + %s, r * u.g.x, r)' % tuple(rest[:2]), D)   # of a temporary, read again
    A = ('col.x < u.h.x', 'col.y > u.h.y', 'col.z <= u.h.z', 'uv.x >= u.g.x')
    for n, e in [('and', '%s && %s'), ('or', '%s || %s'), ('andn', '%s && !(%s)'), ('orn', '%s || !(%s)'), ('nand', '!(%s && %s)'), ('and3', '%s && %s && %s'), ('or3', '%s || %s || %s'), ('ao', '(%s && %s) || %s'), ('oa', '(%s || %s) && %s'), ('xor', '(%s) != (%s)'),
                 ('and4', '%s && %s && %s && %s'), ('or4', '%s || %s || %s || %s')]:
        for j, (yes, no) in enumerate((('col', 'u.g'), ('vec4(1.0)', 'vec4(0.0)'), ('col * u.h.w', 'col'))):
            new('p9_%s_%d' % (n, j), 'predicates', ['bool q = ' + e % A[:e.count('%s')]], 'q ? %s : %s' % (yes, no))
    UI = 'layout(std140, set = 0, binding = 3) uniform U {\n  layout(offset = 0) uint a;\n  layout(offset = 4) uint b;\n  layout(offset = 8) %s c;\n  layout(offset = 32) vec4 h;\n} u;\n'
    H8 = H + '#extension GL_EXT_shader_8bit_storage : require\n#extension GL_EXT_shader_explicit_arithmetic_types_int8 : require\n'
    for n, e, t in [('bit0', '(u.a & 1u) != 0u ? col : u.h', 'uint'), ('bit3', '(u.a & 8u) != 0u ? col : u.h', 'uint'), ('eq0', 'u.a == 0u ? col : u.h', 'uint'), ('two', '(u.a & 1u) != 0u ? ((u.b & 1u) != 0u ? col : col.wzyx) : u.h', 'uint'),
                    ('and', '((u.a & 1u) != 0u && col.x > 0.5) ? col : u.h', 'uint'), ('u8', '(uint(u.c) & 1u) != 0u ? col : u.h', 'uint8_t'), ('u8f', 'col * (float(uint(u.c)) / 255.0)', 'uint8_t'), ('u16f', 'col * float(uint(u.c))', 'uint16_t'),
                    ('mul', '(u.a & 1u) != 0u ? col * u.h : col', 'uint'), ('pos', 'vec4(vec2(uvec2(gl_FragCoord.xy)) * u.h.xy, col.xy)', 'uint'), ('posf', 'vec4(gl_FragCoord.xy * u.h.xy, col.xy)', 'uint'), ('posy', 'vec4(gl_FragCoord.y * u.h.x, col.xyz)', 'uint'),
                    ('posx', 'vec4(gl_FragCoord.x * u.h.x, col.xyz)', 'uint'), ('posz', 'vec4(gl_FragCoord.x - col.x, gl_FragCoord.y - col.y, col.zw) * u.h', 'uint')]:
        new('i9_' + n, 'integers', [], e, UI % t, 'ubo=1 ubo2=1 need16=1' + (' bit8=1' if t == 'uint8_t' else ''), H8 if t == 'uint8_t' else H)
    K = TABLE + OTHER + ('5.0 6.0 7.0 8.0 10.0 16.0 32.0 64.0 100.0 255.0 0.0625 0.75 1.5 0.2 0.4 0.6 0.8 0.7 0.33333334 0.6666667 0.003921569 0.001 0.01 3.1415927 6.2831855 0.31830987 0.2126 0.7152 0.0722 12.92 1.055 2.4 65504.0 0.0001 0.70710677 1.4142135').split()
    for j in range(0, len(K), 4):
        k = 'vec4(%s)' % ', '.join((K[j:j + 4] + K[:4])[:4])
        for n, e in (('mul', 'col * %s'), ('add', 'col + %s'), ('fmac', 'col * u.h + %s'), ('max', 'max(col, %s)')): new('k9_%s_%02d' % (n, j // 4), 'constants', [], e % k)

    # shapes iOS's pipelines have today (the factor of function constant 42 is off): the general formulas, our own names
    Q = 'layout(std140, set = 0, binding = 3) uniform U {\n' + ''.join('  layout(offset = %d) vec4 %s;\n' % (16 * i, x) for i, x in enumerate('abcdeqr')) + '} u;\n'
    M = ['vec4 d = subpassLoad(ip)', 'vec4 e = vec4(d.rgb * u.q.x, d.a)', 'vec3 n = e.rgb / max(d.a, 0.0001)', 'vec4 m = n.x * u.a + n.y * u.b + n.z * u.c + d.a * u.d + u.e', 'float al = clamp(m.a, 0.0, 1.0)', 'vec4 s = ' + S0]
    P0 = lambda f: ['vec3 p = m.rgb * al * %s' % f, 'float pa = al * %s' % f]
    LIM = ['vec3 y = p / max(pa, 0.0001)', 'float mx = max(max(y.x, y.y), y.z)', 'vec3 y1 = mx > u.q.y ? y * (u.q.y / mx) : y', 'vec3 y2 = clamp(y, -0.75, u.q.y)']
    W = 'vec4(e.rgb * (1.0 - pa) + p, clamp(d.a * (1.0 - pa) + pa, 0.0, 1.0))'; MA = gen.TARG + ' ' + gen.UARG + TILE + ' inatt=1 inattk=0 dyn=2 c0only=1'; MD = gen.TEXD + READ + U2 + Q
    for n, f, tail in (('', 's.a', LIM + ['p = u.r.x > 0.0 ? (u.q.z > 0.0 ? y1 : y2) * pa : p']), ('_plain', 's.a', []), ('_col', '(s.a * col.a)', LIM + ['p = u.r.x > 0.0 ? (u.q.z > 0.0 ? y1 : y2) * pa : p']), ('_l0', 's.a', LIM + ['p = y2 * pa']), ('_l1', 's.a', LIM + ['p = y1 * pa'])):
        new('e9_matrix' + n, 'shapes', M + P0(f) + tail, W, MD, MA)
    N = ['vec4 z = texture(t1, vec2(uvec2(gl_FragCoord.xy)) / 32.0, 0.0) - 0.5', 'vec3 c = s.rgb + z.rgb * u.q.x * s.a', 'float a = clamp(s.a + (s.a > 0.0 && s.a < 1.0 ? z.a * u.q.x : 0.0), 0.0, 1.0)', 'float lim = any(greaterThan(abs(s.rgb), vec3(s.a))) ? 1e30 : a', 'c = min(c, vec3(lim * u.q.y))']
    for v, s in (('', S0), ('_cl', 'texture(t, clamp(uv, u.a.xy, u.a.zw), u2.bias)'), ('_col', 'col * ' + S0)):
        for b in ('', '_bl'): new('e9_dither%s%s' % (v, b), 'shapes', ['vec4 s = ' + s] + N, 'vec4(c, a)', gen.TEX2D + U2 + Q, gen.TARG + ' tex2=1 ' + gen.UARG + (' blend=3' if b else '') + TILE + ' dyn=1 c0only=1')
    for w in (5, 9):
        P = ['vec4 w = vec4(0.0)'] + ['w += texture(t, uv + u.%s.%s, u2.bias) * u.%s.%s' % ('abcde'[i // 2], ('xy', 'zw')[i % 2], 'qrd'[i // 4] if w == 5 else ('qr' + 'e')[i // 4], 'xyzw'[i % 4]) for i in range(w)]
        new('e9_blur%d' % w, 'shapes', P, 'w', gen.TEXD + U2 + Q, gen.TARG + ' ' + gen.UARG + TILE + ' dyn=1 c0only=1')
    assert len({x['name'] for x in out}) == len(out)
    return out


if __name__ == '__main__':
    from collections import Counter
    L = frag9(); print(len(L), Counter(x['name'].split('_')[0] for x in L), 'held', sum(x['held'] for x in L))
    for n in ('r9f_003', 'r9h_004', 'r9x_004', 'r9p_002', 'r9s_005', 's9_h7xy', 'e9_matrix'):
        f = next(x for x in L if x['name'] == n)['frag']; print('==', n); print(f[f.index('void main'):])
