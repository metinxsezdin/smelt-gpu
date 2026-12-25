#!/usr/bin/env python3
"""Capture package caprims: iOS's fixed_frag b20a27 and 80d4bb, the four rims (1.46 and 1.47 % of run1's binds), in our own GLSL. Compile only.
usage: gencaprims.py OUTDIR    writes the package (RIMS_TESTS: the output of `tests`)       gencaprims.py tests    the reader's tests       gencaprims.py read OUTDIR    the bar of pred.txt
 b_v, b_k   b20a27 for draws whose constants are as in every recorded draw (w1 = w2 = 1, c1 = c2 = 0, light (0, -1), inset 0, flag 0, no round normal, limits (> 0, 0)), without the discard
 c_v, c_k   80d4bb likewise     v: every step rounded as iOS's module is written; k: only the roundings that iOS's live program has, each through packHalf2x16 and back
 gencaprims.py second OUTDIR   caprims2, written after caprims was read: in b_all all but the overlay's strength was iOS's b20a27, in b_k the strength but for how the width 1 was written. So there both, and
                            _if, _two  the branch on the limit kept, with iOS's one way or both (without it the vendor joins the last two steps into one), roundings of k, the matrix of v
                            _pre       no branch, the last steps `precise`      the corner's normal chosen between finished vectors, in c_alt by two `?` of numbers
       gencaprims.py third OUTDIR   caprims3, after caprims2: its forms were iOS's but for one rounding, that of rims 1 and 2 in front of the sum with 3 and 4. _m: the last product of these two marked NoContraction;
                            _s: the two sums marked      both from _if
 b_all      b20a27 whole: every constant read, the discard too     rim: its first rim alone     press: r / max(c + 1 - c r, .0001) for four halves c     pick: comparisons that choose 0 or 1
The byte offsets are iOS's: such a program can read iOS's own buffer 1."""
import collections, hashlib, inspect, math, os, pickle, random, struct, sys, types   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]; sys.setrecursionlimit(100000)
import gencapcopy as cc, matrun as m
P = os.environ['PVRSP']; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest(); READER = [os.path.join(HERE, f) for f in ('gencaprims.py', 'gencapnext.py', '../tools/learn/symrun.py', '../tools/learn/matrun.py', '../tools/learn/fdec.py')]
HEAD = '''#version 450
#extension GL_EXT_shader_explicit_arithmetic_types_float16 : require
#extension GL_EXT_shader_16bit_storage : require
layout(input_attachment_index = 0, set = 0, binding = 2) uniform subpassInput c0;
layout(std140, set = 0, binding = 3) uniform U {
  layout(offset = 0) vec4 f0;
  layout(offset = 16) vec4 f4;
  layout(offset = 32) vec4 f8;
  layout(offset = 96) f16vec4 m0;
  layout(offset = 104) f16vec4 m1;
  layout(offset = 112) f16vec4 m2;
  layout(offset = 120) f16vec4 m3;
  layout(offset = 128) f16vec4 m4;
  layout(offset = 136) f16vec2 lim;
  layout(offset = 148) f16vec2 s;
  layout(offset = 208) f16vec4 h0;
  layout(offset = 216) f16vec4 h4;
  layout(offset = 224) f16vec4 h8;
  layout(offset = 232) f16vec4 h12;
  layout(offset = 240) f16vec4 h16;
  layout(offset = 248) f16vec4 a;
  layout(offset = 256) f16vec4 b;
} u;
layout(location = 0) noperspective in vec2 uv;
layout(location = 1) noperspective in vec4 col;
layout(location = 0) out vec4 o;
#define F(x) uintBitsToFloat(x)
#define TINY 0.00010001659393310547
float p1(float x) { return unpackHalf2x16(packHalf2x16(vec2(x, 0.0))).x; }
vec3 p3(vec3 x) { return vec3(unpackHalf2x16(packHalf2x16(x.xy)), p1(x.z)); }
vec4 p4(vec4 x) { return vec4(unpackHalf2x16(packHalf2x16(x.xy)), unpackHalf2x16(packHalf2x16(x.zw))); }
%s
void main() {
%s}
'''
# H: a rounding that iOS's live program has; G: one that its module has and the live program leaves out
STYLE = {'v': '#define H(x) float(float16_t(x))\n#define H4(x) vec4(f16vec4(x))\n#define G(x) float(float16_t(x))\n#define G3(x) vec3(f16vec3(x))\n#define G4(x) vec4(f16vec4(x))', 'k': '#define H(x) p1(x)\n#define H4(x) p4(x)\n#define G(x) (x)\n#define G3(x) (x)\n#define G4(x) (x)',
         'n': '#define H(x) p1(x)\n#define H4(x) vec4(f16vec4(x))\n#define G(x) (x)\n#define G3(x) (x)\n#define G4(x) (x)'}
PIC = '  vec4 d = subpassLoad(c0);\n  vec4 e = vec4(G3(d.rgb * float(u.s.y)), d.a);\n'
SIGNS = '  float sx = uv.x >= 0.0 ? 1.0 : -1.0, sy = uv.y >= 0.0 ? 1.0 : -1.0;\n'
BOX = '  float qx = H(abs(uv.x) - u.f0.x), qy = H(abs(uv.y) - u.f0.y), out_ = max(qx, qy);\n' + SIGNS + '  vec2 n = (qx > qy ? vec2(1.0, 0.0) : vec2(0.0, 1.0)) * vec2(sx, sy);\n'
CORNER = '''  float out_; vec2 n;
  {
  vec2 a = abs(uv);
  float r = abs(u.f8.z), k = r * F(0x3FC3AB4Bu), w = mix(k, r, max(u.f8.x, u.f8.y));
  vec2 q = a - u.f0.xy + w, t = max(vec2(0.0), (a - u.f0.xy + k) / k);
  float l = sqrt(dot(abs(t), abs(t))), hi = max(abs(t).x, abs(t).y), lo = min(abs(t).x, abs(t).y);
  float g = clamp(lo / hi, 0.0, 1.0); g = hi == 0.0 ? 0.0 : g;
  float y = (F(0x4049FC11u) - g * F(0x3F6D11E0u)) * g;
  y = (y + F(0xC06909C0u)) * g;
  y = (y + F(0x3FA24ECFu)) * g;
  y = g * g * clamp(l, 0.0, 1.0) * (y + F(0x3E897CE5u));
  float far = (l + 1.0) + -1.0 / (1.0 - y);
  vec2 c = max(vec2(0.0), abs(t) * F(0x3FC3AB4Bu) + F(0xBF075697u));
  float near = sqrt(dot(c, c)) * F(0x3F277765u) + F(0x3EB11136u);
  float s0 = mix(far, near, u.f8.x), s1 = mix(far, near, u.f8.y), z = abs(t).y > abs(t).x ? 1.0 : -1.0;
  float D = G(mix(s0, s1, clamp(0.5 - z + z * g, 0.0, 1.0)) - 1.0);
  vec2 v = max(vec2(0.0), q); v = inversesqrt(dot(v, v)) * v; v = vec2(G(v.x), G(v.y));
  out_ = G(min(H(max(q.x, q.y)), 0.0) + G(k * D));
  n = G(v.x + v.y) > 0.0 ? v : q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0);
  }
''' + SIGNS + '  n *= vec2(sx, sy);\n'
ROUND = '  vec2 ex = vec2(uv.x, u.f0.x * uv.y / u.f0.y); ex = inversesqrt(dot(ex, ex)) * ex;\n  n = mix(n, vec2(G(ex.x), G(ex.y)), G(u.f0.w));\n'
UNIT = '  n = G(inversesqrt(G(dot(n, n)))) * n; n = vec2(G(n.x), G(n.y));\n  n = vec2(G(u.f4.x * n.x + u.f4.y * n.y), G(u.f4.z * n.x + u.f4.w * n.y));\n  float iv = G(1.0 / G(sqrt(G(dot(n, n))))); n = vec2(G(iv * n.x), G(iv * n.y));\n'
FEW = '  float X = -out_, light = -n.y;\n'
MANY = '  float X = (float(u.h16.z) != 0.0 ? iv : 1.0) * (-out_ - float(u.h8.w)), light = G(dot(vec2(u.h0.w, u.h4.x), n));\n'
EDGE = '  float fw = max(fwidthFine(X), F(0x38D1B717u)), e0 = clamp(X / fw + 0.5, 0.0, 1.0);\n'
def lit(a, sign): return 'clamp(G((%slight - float(%s)) / max(G(1.0 - float(%s)), TINY)), 0.0, 1.0)' % (sign, a, a)
def soft(n, w, a, sign): x = 'X' if w is None else 'X / float(%s)' % w; ww = '1.0' if w is None else 'float(%s)' % w; return '  float q%d = clamp(%s, 0.0, 1.0);\n  float r%d = G(e0 * mix(q%d < 1.0 ? 1.0 : 0.0, 1.0 - q%d, float(u.h8.z)) * clamp((%s - X) / fw + 0.5, 0.0, 1.0) * %s);\n' % (n, x, n, n, n, ww, lit(a, sign))
def hard(n, w, a, sign): return '  float r%d = G(e0 * (1.0 - clamp(X / float(%s), 0.0, 1.0)) * clamp((float(%s) - X) / fw + 0.5, 0.0, 1.0) * %s);\n' % (n, w, w, lit(a, sign))
def press(n, c): return '  r%d = G(r%d / max(G(-float(%s) * r%d + G(float(%s) + 1.0)), TINY));\n' % (n, n, c, n, c)
SUM = '  float s = G(G(G(r3 + r1) * float(u.a.a)) + G(G(r4 + r2) * float(u.b.a)));\n'
def paint(both):
    b = '''  vec3 i = G3(e.rgb / max(e.a, TINY));
  vec4 r = H4(i.x * vec4(u.m0));
  r = H4(r + H4(i.y * vec4(u.m1)));
  r = H4(r + H4(i.z * vec4(u.m2)));
  r = H4(r + H4(e.a * vec4(u.m3)));
  r = H4(r + vec4(u.m4));
  float al = clamp(r.a, 0.0, 1.0);
  vec4 p = G4(vec4(G3(r.rgb * al), al) * s);
'''
    cut = '    vec3 y = G3(p.rgb / max(p.a, TINY));\n%s    p.rgb = G3(y * p.a);\n'; low = 'y = clamp(y, -0.75, float(u.lim.x));\n'
    b += ('  if (u.lim.x > 0.0) {\n' + cut % ('    if (u.lim.y > 0.0) {\n      float x = max(max(y.r, y.g), y.b);\n      if (x > u.lim.x) y = G3(G(float(u.lim.x) / x) * y);\n    } else ' + low) + '  }\n') if both else '  {\n' + cut % ('    ' + low) + '  }\n'
    return b + '  float g_ = G(1.0 - p.a);\n  vec4 f = G4(G4(g_ * e) + p);\n  f.a = clamp(f.a, 0.0, 1.0);\n  o = vec4(vec3(f16vec3(float(u.s.x) * f.rgb)), f.a);\n'


def shaders():
    L = []; few = FEW + EDGE + soft(1, None, 'u.h0.y', '') + soft(2, None, 'u.h4.z', '-') + hard(3, 'u.h12.x', 'u.h12.y', '') + hard(4, 'u.h12.w', 'u.h16.x', '-') + press(3, 'u.h12.z') + press(4, 'u.h16.y') + SUM + paint(False)
    job = lambda n, st, body, why: L.append(dict(name=n, masks='f00', frag=HEAD % (STYLE[st], body), vert3=cc.VERT, why=why))
    for n, box in (('b', BOX), ('c', CORNER)):
        for st in 'vk': job('%s_%s' % (n, st), st, PIC + box + UNIT + few, {'b': 'b20a27', 'c': '80d4bb'}[n])
    top = BOX + ROUND + UNIT + MANY + EDGE + soft(1, 'u.h0.x', 'u.h0.y', '')
    job('b_all', 'v', PIC + top + soft(2, 'u.h4.y', 'u.h4.z', '-') + hard(3, 'u.h12.x', 'u.h12.y', '') + hard(4, 'u.h12.w', 'u.h16.x', '-') + '  if (G(G(G(r2 + r1) + r3) + r4) < TINY || X < -5.0) discard;\n' + press(1, 'u.h0.z') + press(2, 'u.h4.w') + press(3, 'u.h12.z') + press(4, 'u.h16.y') + SUM + paint(True), 'b20a27 whole')
    job('rim', 'v', top + '  o = vec4(r1, 0.0, 0.0, 1.0);\n', 'one rim'); four = ('u.h0.z', 'u.h4.w', 'u.h12.z', 'u.h16.y')
    job('press', 'k', ''.join('  float r%d = col.%s;\n' % (i + 1, 'xyzw'[i]) + press(i + 1, c) for i, c in enumerate(four)) + '  o = vec4(r1, r2, r3, r4);\n', 'values handed on twice')
    job('pick', 'k', '  float a = col.x > uv.x ? 0.0 : 1.0, b = col.y >= uv.y ? 0.0 : 1.0, c = col.z <= uv.x ? 0.0 : 1.0, s = col.w + uv.y;\n  o = vec4(a * col.y, b * col.z, c * col.w, s > 0.0 ? s * uv.x : col.x);\n', 'comparisons that choose')
    return L


def shaders2():
    L = []; one = 'if (u.lim.x > 0.0) {\n    vec3 y = p.rgb / max(p.a, TINY);\n    y = clamp(y, -0.75, float(u.lim.x));\n    p.rgb = y * p.a;\n  }\n'; strength = '  float s = (r3 + r1) * float(u.a.a) + (r4 + r2) * float(u.b.a);\n'
    # the width 1 out of its register: written as 1.0 the vendor multiplies (1 - x) r out (caprims b_k)
    wide = lambda n, w, a, sign: soft(n, None, a, sign).replace('(1.0 - X)', '(float(%s) - X)' % w)
    rims = FEW + EDGE + wide(1, 'u.h0.x', 'u.h0.y', '') + wide(2, 'u.h4.y', 'u.h4.z', '-') + hard(3, 'u.h12.x', 'u.h12.y', '') + hard(4, 'u.h12.w', 'u.h16.x', '-') + press(3, 'u.h12.z') + press(4, 'u.h16.y')
    a, b = '  n = G(v.x + v.y) > 0.0 ? v : q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0);\n', '  vec2 side = q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0);\n  n = mix(side, v, bvec2(G(v.x + v.y) > 0.0));\n'; assert CORNER.count(a) == 1; whole = paint(True); only = paint(False); i = only.index('  {\n    vec3 y ='); j = only.index('  float g_ =')
    way = {'if': ('n', strength + only[:i] + '  ' + one + only[j:]), 'two': ('n', strength + whole), 'pre': ('n', strength + (only[:i] + '  precise vec3 ov = clamp(p.rgb / max(p.a, TINY), -0.75, float(u.lim.x)) * p.a;\n  precise float g_ = 1.0 - p.a;\n  precise vec3 f = g_ * e.rgb + ov;\n  precise float fa = g_ * e.a + p.a;\n  o = vec4(vec3(f16vec3(float(u.s.x) * f)), clamp(fa, 0.0, 1.0));\n')), 'alt': ('n', strength + whole)}
    alt = b[:b.index('  n = mix')] + '  bool k_ = v.x + v.y > 0.0;\n  n = vec2(k_ ? v.x : side.x, k_ ? v.y : side.y);\n'
    for n, box in (('b', BOX), ('c', CORNER.replace(a, b))):
        for w, (st, end) in way.items():
            if w == 'alt':
                if n == 'b': continue
                box = CORNER.replace(a, alt)
            L.append(dict(name='%s_%s' % (n, w), masks='f00', frag=HEAD % (STYLE[st], PIC + box + UNIT + rims + end), vert3=cc.VERT, why={'b': 'b20a27', 'c': '80d4bb'}[n]))
    return L


def shaders3():
    L = []; a = '  float s = (r3 + r1) * float(u.a.a) + (r4 + r2) * float(u.b.a);\n'
    for x in shaders2():
        if x['name'][2:] == 'if': assert x['frag'].count(a) == 1; f = x['frag'].replace(a, '  float sa = r3 + r1, sb = r4 + r2;\n  float s = sa * float(u.a.a) + sb * float(u.b.a);\n'); L += [dict(x, name=x['name'][:2] + e, frag=f, marks=k) for e, k in (('m', ('r1', 'r2')), ('s', ('sa', 'sb')))]
    return L


def mark_these(b, names):
    """the module with NoContraction on the products or sums that are stored first into these variables, and nowhere else"""
    w = list(struct.unpack('<%dI' % (len(b) // 4), b)); i = 5; I = []
    while i < len(w): n = w[i] >> 16; I.append(w[i:i + n]); i += n
    op = lambda x: x[0] & 0xffff; name = lambda x: struct.pack('<%dI' % (len(x) - 2), *x[2:]).split(b'\0')[0].decode(); var = {name(x): x[1] for x in I if op(x) == 5}; ids = []
    made = {x[2]: op(x) for x in I if op(x) in (129, 131, 133, 136, 12, 61)}                     # FAdd, FSub, FMul, FDiv, a function of GLSL, a load
    for n in names:
        v = next(x[2] for x in I if op(x) == 62 and x[1] == var[n])
        if made.get(v) not in (129, 133): raise SystemExit('%s is neither a sum nor a product: %s' % (n, made.get(v)))
        ids.append(v)
    if any(op(x) == 71 and x[2] == 42 for x in I): raise SystemExit('marks are there already')
    at = next(k for k, x in enumerate(I) if 19 <= op(x) <= 39 or op(x) in (41, 42, 43, 44)); I[at:at] = [[3 << 16 | 71, v, 42] for v in ids]
    return struct.pack('<%dI' % (5 + sum(map(len, I))), *w[:5], *(y for x in I for y in x))


# ---- the reader: symrun with what the two live programs need besides. Readings from these two, unless said otherwise; the two hold together only if all of them are so (test 1)
_dec = m.dec
def dec(g):
    """a value goes to the next group AND an operand is handed on beside it (bit 54 clear, one of bits 5, 8, 18 set); a sum with a test for > 0 (operation bits 13, 49, with 45), as the move has it"""
    # bit 64 is the 128 of a shared register in operand A: nine groups of caprims2, registers 128 and 130, where the block has the number; it stands in no other capture of ours [reading; fdec takes it for a wait]
    if len(g) == 3 and g[2] & 1:
        d = dec((g[0], g[1], g[2] & ~1))
        if d.get('A', ' ')[0] != 'S': raise m.No('bit 64 without a shared register in A')
        d['A'] = ('S', d['A'][1] + 128, *d['A'][2:]); return d
    try: return _dec(g)
    except m.No as e: why = e
    w = list(g)
    if len(w) < 3: w[-1] &= 0x7fffffff; w += [0x400808, 0x400][len(w) - 1:]; w[-1] |= 1 << 31
    b = sum(v << 32 * i for i, v in enumerate(w)); more = {}
    if {p for p in (7, 13, 17, 44, 48, 49, 53, 61, 62) if b >> p & 1} == {13, 49} and b >> 45 & 1: b &= ~(1 << 49 | 1 << 45); more['test'] = True
    if not b >> 54 & 1 and b & (1 << 5 | 1 << 8 | 1 << 18) and b >> 17 & 7 != 7:
        more.update(hand={(0, 0): 'A', (1, 0): 'B', (0, 1): 'C', (1, 1): 'D'}[b >> 73 & 1, b >> 76 & 1], place=b >> 67 & 1); b = (b | 1 << 54) & ~(1 << 73 | 1 << 76 | 1 << 67)
    if not more: raise why
    d = _dec(tuple(b >> 32 * i & 0xffffffff for i in range(3))); d.update(more)
    if 'extra' in d or more.get('hand') == 'D': raise m.No('a value handed on twice, of another kind')
    return d


PATCH = [('{1: 0, 2: 1, 4: 2, 8: 4, 16: 8}', '{1: 0, 2: 1, 4: 2, 8: 4, 12: 6, 16: 8}'),                                     # a load of three numbers: 80d4bb's f8, f9, f10
         ("d.get('test') and op != 'mov'", "d.get('test') and op not in ('mov', 'add')"),
         # behind caprims, after its captures were seen: a compare under a condition leaves the old answer where the condition does not hold (`a && b`, `a || b`: learn9's p9_*); a product of two pairs sums both products
         ("        if op == 'cmp':\n", "        if op == 'cmp' and 'ifp' in d: before = pred\n        if op == 'cmp':\n"),
         ("(('cmp', q, a, c), True)\n", "(('cmp', q, a, c), True)\n            if 'ifp' in d: pred = (('both', before[0], d['ifp'] == before[1], *pred, *before), True)\n"),
         ("    def ite(p, a, b): return a if", "    def ite(p, a, b):\n        if p[0] == 'both':                                      # (.., the condition, how it must be, then this compare, else the old one)\n            new, old = (ite(p[3], *((a, b) if p[4] else (b, a))), ite(p[5], *((a, b) if p[6] else (b, a)))); return ite(p[1], *((new, old) if p[2] else (old, new)))\n        return a if"),
         ("                    elif op == 'add' and pair(a) and not pair(c):", "                    elif op == 'mul' and pair(a) and pair(b): x = terms(half, [(a[0], b[0]), (a[1], b[1])])\n                    elif op == 'add' and pair(a) and not pair(c):"),
         # X is a place of its own: a result without bit 18 goes there, an operand of the third bank reads it. A unary group: bits 27 and 29 its operand comes from X, 23 and 26 its result goes there, 30 the result register's 16
         ("            if d.get('fwd') == (5, 8): X.pop(n, None)                                         # what X held is not to be trusted then, see matrun\n", ''), ("to = {} if d.get('fwd') == (5, 8) else I if", "to = X if d.get('fwd') == (5, 8) else I if"),
         ("to, of, held, name = d; x = ('u', name, value(reg(R, 'R', of), 'f32'))", "to, of, held, name = d; q = set(name); name = tuple(b for b in name if b not in (23, 26, 27, 29, 30))\n            if len(q & {23, 26}) == 1 or len(q & {27, 29}) == 1 or 30 in q and 23 in q: raise No('a unary group of another kind')\n            to += 16 * (30 in q); x = ('u', name, value(reg(X if 27 in q else R, 'X' if 27 in q else 'R', of), 'f32'))"),
         ("            R[to] = ('f', x); continue\n        op =", "            (X if 23 in q else R)[to] = ('f', x); continue\n        if kind == 'flag': pred = (('flag',), True); continue\n        op =")]


_blocks = m.blocks
def blocks(P):
    """behind caprims2, after its captures were seen: one more order of the marks, if .. join: a test that fails goes on at the join (caprims2 *_if: one way of the limit alone)"""
    F = [(k, n) for n, (k, _, _) in enumerate(P) if k in ('if', 'else', 'end', 'skip', 'back', 'join')]; return {F[0][1]: F[1][1]} if [k for k, _ in F] == ['if', 'join'] else _blocks(P)


def reader():
    src = open(os.path.join(HERE, '../tools/learn/symrun.py')).read()
    for a, b in PATCH:
        if src.count(a) != 1: raise SystemExit('symrun.py is another: ' + a[:60])
        src = src.replace(a, b)
    s = types.ModuleType('symrims'); s.__file__ = os.path.join(HERE, '../tools/learn/symrun.py'); exec(compile(src, 'symrims', 'exec'), s.__dict__); s.m.dec = dec; s.m.blocks = blocks; return s


def items(s, words):
    """the program's calculations; what is not read is named. The discard's groups and the sum's compare in front of them are left out (they change no value), and so are groups known to make none of the values"""
    G = m.groups(words); Q, un = [], []; end = G.index(m.END); cut = next((i for i, g in enumerate(G) if g == (0x800041dc,)), None); drop = set(range(cut - 1, cut + 4)) if cut else set()
    for i, g in enumerate(G[:end]):
        if i in drop: continue
        if g[0] & 0xff == 0x78 and len(g) == 3: Q.append(('flag', None, i)); continue                          # the draw's flag asked [reading: one such group in each]
        try: L = s.parse(list(g) + list(m.END))
        except s.No as e: un.append((i, str(e))); L = []
        for k, d, _ in L:
            if k == 'other': un.append((i, d))
            else: Q.append((k, d, i))
    return Q, un


ORDER = {'b20a27': {1: 'f0', 2: 'f4', 3: 'h16', 4: 'h8', 5: 'h0', 6: 'h4', 7: 'h12', 137: 'b', 138: 'a', 139: 's150', 140: 'm0', 141: 'm1', 143: 'm2', 146: 'lim', 185: 'm3', 187: 'm4', 238: 's148'},
         '80d4bb': {10: 'f8', 17: 'f0', 109: 'f4', 114: 'h16', 117: 'h8', 124: 'h0', 132: 'h4', 170: 'h12', 206: 'b', 207: 'a', 208: 's150', 209: 'm0', 210: 'm1', 212: 'm2', 215: 'lim', 254: 'm3', 256: 'm4', 307: 's148'}}
f32 = lambda i: struct.unpack('<f', struct.pack('<I', i))[0]; TINY, FLOOR = 0.00010001659393310547, -.75
BLOCK = {'b20a27': {68: TINY, 69: FLOOR}, '80d4bb': {52: f32(0x3FC3AB4B), 53: f32(0xBF075697), 56: f32(0x3F6D11E0), 57: f32(0x4049FC11), 77: f32(0xC06909C0), 78: f32(0x3FA24ECF), 79: f32(0x3E897CE5), 58: f32(0x3F277765), 59: f32(0x3EB11136), 80: TINY, 81: FLOOR}}
def live(k): return list(next(iter(pickle.load(open(P + '/learn4work/uipl3.pkl', 'rb'))[k])))


def named(k, words=None, last=None, s=None):
    """iOS's live program as four expressions over names: ('v', name): p.x p.y, c.0..3 the picture, f0..f11, h0..h27, m0.0..m4.3, s148, s150, lim.0; ('n', number). Which load has which bytes is a reading, held by test 1"""
    s = s or reader(); Q, un = items(s, words or live(k)); at = {'b20a27': (49, 14), '80d4bb': (7, None)}[k]; put = lambda a, l: Q.__setitem__(slice(*(2 * [next(i for i, x in enumerate(Q) if x[2] > a)])), [('fill', x, a) for x in l])
    put(at[0], [(z, 600 + z) for z in range(4)])
    if k == 'b20a27': put(14, [(4, 700)])                                          # f3 through a half and back
    else: put(22, [(11, 711)]); put(16, [(10, 710)])
    lim = 1000 + 10 * next(g for g, n in ORDER[k].items() if n == 'lim'); o, _ = s.run(Q, {('flag',): True, ('cmp', 'gt', ('in', lim, 'lo'), s.ZERO): True, ('cmp', 'gt', ('in', lim, 'hi'), s.ZERO): False}, last=last)
    def leaf(x):
        n, t = x[1:]
        if x[0] == 's': return ('n', BLOCK[k][n])
        if n >= 1000:
            w, j = ORDER[k][(n - 1000) // 10], (n - 1000) % 10; j = j if t == 'f32' else 2 * j + (t == 'hi')
            return ('v', w) if w[0] == 's' else ('v', '%s%d' % (w[0], int(w[1:]) + j)) if w[0] in 'fh' else ('v', '%s.%d' % (w, j)) if w[0] in 'ml' else ('v', 'h%d' % ({'a': 20, 'b': 24}[w] + j))
        if n >= 700: return ('v', {700: 'f3', 710: 'px', 711: 'py'}[n])
        return ('v', {10: 'px', 11: 'py'}[n]) if n < 600 else ('v', 'c.%d' % (n - 600))
    return [rebuild(s, x, leaf) for x in o], un


COMMON = {'h0': 1, 'h5': 1, 'h2': 0, 'h7': 0, 'h3': 0, 'h4': -1, 'h11': 0, 'f3': 0}                      # as in all 4,366 recorded draws; flag 0 and the limits (> 0, 0) chose the way already


def rebuild(s, x, leaf):
    """the same expression with other leaves, once more through symrun's own rules (a product with 0 or 1, a sum with 0)"""
    memo = {}
    def go(x):
        if id(x) in memo: return memo[id(x)]
        t = x[0]; e = [go(y) if isinstance(y, tuple) and y and isinstance(y[0], str) else y for y in x[1:]] if t not in 'fh' else None
        if t in ('in', 's', 'v', 'n'): r = leaf(x)
        elif t in 'fh':
            q = 'f32' if t == 'f' else 'h'; y = x[1]
            if y[0] == '+': r = [((go(z[1][0]), go(z[1][1])), n) if z[0] == '*' else (go(z), n) for z, n in y[1]]; r = s.terms(q, [(s.neg(a[0]) if n else a[0], a[1]) for a, n in r if isinstance(a[0], tuple)], tuple(s.neg(a) if n else a for a, n in r if not isinstance(a[0], tuple)))
            elif y[0] == '*': r = s.terms(q, [(go(y[1][0]), go(y[1][1]))])
            elif y[0] in ('dx', 'dy'): r = (t, (y[0], go(y[1])))
            else: r = s.conv(q, go(y))
        elif t == 'neg': r = s.neg(e[0])
        elif t in ('max', 'min'):
            a, b = go(x[1][0]), go(x[1][1]); r = s.ONE if t == 'max' and s.ONE in (a, b) and ('n', TINY) in (a, b) else (t, (a, b))
        elif t == 'u': r = s.ONE if e[1] == s.ONE and x[1] == () else ('u', x[1], e[1])                         # 1 / 1
        elif t == 'sat': r = e[0] if e[0] in (s.ZERO, s.ONE) or e[0][0] == 'sat' else ('sat', e[0])
        else: r = (t, *e)
        memo[id(x)] = r; keep.append(x); return r
    keep = []; return go(x)


def few(s, L):
    c = {k: s.ONE if v == 1 else s.ZERO if v == 0 else s.neg(s.ONE) for k, v in COMMON.items()}; return [rebuild(s, x, lambda y: c.get(y[1], y) if y[0] == 'v' else y) for x in L]


KV = {0: 0., 1: 1., 38: m.K38, 40: 2., 42: .5, 58: -1., 104: 5.}                                          # the vendor's constants used here


def value(x, env):
    """an expression on numbers: every rounding as it stands, reciprocals and roots rounded once"""
    memo = {}; R = {'f': lambda v: m.fast(v, False), 'h': lambda v: m.fast(v, True)}
    def f(x):
        if id(x) in memo: return memo[id(x)]
        t = x[0]
        if t in ('v', 'in', 's'): v = env(x)
        elif t == 'n': v = x[1]
        elif t == 'k':
            if x[1] not in KV: raise m.No('constant %d' % x[1])
            v = KV[x[1]]
        elif t == 'neg': v = -f(x[1])
        elif t == 'abs': v = abs(f(x[1]))
        elif t == 'sat': v = min(max(f(x[1]), 0.), 1.)
        elif t in 'fh':
            y = x[1]
            if y[0] == '+': v = R[t](sum((-1 if n else 1) * (f(z[1][0]) * f(z[1][1]) if z[0] == '*' else f(z)) for z, n in y[1]))
            elif y[0] == '*': v = R[t](f(y[1][0]) * f(y[1][1]))
            elif y[0] in ('dx', 'dy'): v = env((y[0],))
            else: v = R[t](f(y))
        elif t in ('max', 'min'): v = (max if t == 'max' else min)(f(x[1][0]), f(x[1][1]))
        elif t == 'ite': v = f(x[2]) if f(x[1]) else f(x[3])
        elif t == 'cmp': a, b = f(x[2]), f(x[3]); v = {'gt': a > b, 'ge': a >= b, 'eq': a == b}[x[1]]
        elif t == 'flag': v = True
        elif t == 'part': v = f(x[1])
        elif t == 'u': a = f(x[2]); v = math.copysign(math.inf, a) if a == 0 else R['f'](1 / math.sqrt(a) if 17 in x[1] else 1 / a)
        else: raise m.No('%s on numbers' % t)
        memo[id(x)] = v; return v
    return f(x)


def flat(x):
    """a sign in front of a sum goes into the sum: a rounding is symmetric"""
    memo = {}; keep = []
    def f(x):
        if id(x) in memo: return memo[id(x)]
        if x[0] == 'neg' and x[1][0] in 'fh' and x[1][1][0] == '+': r = (x[1][0], ('+', tuple((f(z), not n) for z, n in x[1][1][1])))
        elif x[0] == '+': r = ('+', tuple((f(z), n) for z, n in x[1]))
        elif x[0] in ('*', 'max', 'min'): r = (x[0], (f(x[1][0]), f(x[1][1])))
        else: r = tuple(f(y) if isinstance(y, tuple) and y and isinstance(y[0], str) else y for y in x)
        memo[id(x)] = r; keep.append(x); return r
    return f(x)


LEAF = ('v', 'n', 'in', 's')


def match(A, B, limit=400000, where=None):
    """one map of places that makes our expressions B iOS's A: {place of ours: iOS's name or number}, or None. The rules are symrun's `same`; here a pair that was shown once is not shown again, and two that differ in
    shape are told apart at once.
    What the draw's constants alone make, the vendor makes once a draw, and ours has one shared register for it (capnext: h(c a)). So a shared register may stand for such an expression of iOS's, and the map says which:
    our block of constants must hold just that. For nothing that a pixel has a part in"""
    A, B = [flat(x) for x in A], [flat(x) for x in B]; form = {}; left = [limit]; still = {}
    def fixed(x):
        if id(x) not in still:
            still[id(x)] = x[1][:2] not in ('px', 'py', 'c.') if x[0] == 'v' else x[0] == 's' or x[1] >= 1000 if x[0] in ('s', 'in') else x[0] in ('n', 'k') or x[0] not in ('dx', 'dy') and all(fixed(y) for y in parts(x))
        return still[id(x)]
    def parts(x): return [z for z, _ in x[1]] if x[0] == '+' else list(x[1]) if x[0] in ('*', 'max', 'min') else [y for y in x[1:] if isinstance(y, tuple) and y and isinstance(y[0], str)]
    def shape(x):
        if id(x) in form: return form[id(x)]
        if x[0] in LEAF or fixed(x): r = 0
        elif x[0] == '+': r = hash(('+', tuple(sorted((shape(z), n) for z, n in x[1]))))
        elif x[0] in ('*', 'max', 'min'): r = hash((x[0], tuple(sorted(map(shape, x[1])))))
        elif x[0] == 'cmp' and x[1] == 'eq': r = hash(('eq', tuple(sorted(map(shape, x[2:])))))
        else: r = hash(tuple(shape(y) if isinstance(y, tuple) and y and isinstance(y[0], str) else y for y in x))
        form[id(x)] = r; return r
    import itertools; fits = {}
    def orders(x, y):
        p, q, sums = (x[2:], y[2:], False) if x[0] == 'cmp' else (x[1], y[1], x[0] == '+')
        return [[(a[0], q[i][0]) if sums else (a, q[i]) for a, i in zip(p, o)] for o in itertools.permutations(range(len(q))) if len(p) == len(q) and all((not sums or a[1] == q[i][1]) and fit(a[0] if sums else a, q[i][0] if sums else q[i]) for a, i in zip(p, o))]
    def free(x): return x[0] in ('+', '*', 'max', 'min') or x[0] == 'cmp' and x[1] == 'eq'
    def fit(x, y):
        """could they be the same, places left aside? What does not fit is not tried in any order"""
        k = id(x), id(y)
        if k not in fits:
            if shape(x) != shape(y): r = False
            elif y[0] in LEAF or x[0] in LEAF: r = y[0] in LEAF and (x[0] in LEAF or y[0] == 's' and fixed(x))
            elif x[0] != y[0] or len(x) != len(y): r = False
            elif free(x): r = bool(orders(x, y))
            else: r = all(fit(a, b) if isinstance(a, tuple) and a and isinstance(a[0], str) else a == b for a, b in zip(x[1:], y[1:]))
            fits[k] = r
        return fits[k]
    M, N, shown, trail = {}, {}, set(), []
    def undo(n):
        while len(trail) > n:
            k, a, b = trail.pop()
            if k: del M[b]; N[a] -= 1
            else: shown.discard((a, b))
    def go(todo, later=None):
        """todo: a linked list of pairs still to be shown; later: those with more than one order, taken up when nothing else is left"""
        while todo or later:
            now = todo is not None
            if now: (x, y), todo = todo
            else: (x, y), later = later
            left[0] -= 1
            if left[0] < 0: raise m.No('too many orders to try')
            if (id(x), id(y)) in shown: continue
            if y[0] in LEAF or x[0] in LEAF:
                if y[0] not in LEAF or not (x[0] in LEAF or y[0] == 's' and fixed(x)): return False
                if y in M:
                    if M[y] != x: return False
                    continue
                # iOS's name stands for one place of ours; a number may stand in several
                if x[0] not in ('n', 'k') and N.get(x, 0): return False
                M[y] = x; N[x] = N.get(x, 0) + 1; trail.append((1, x, y)); continue
            if shape(x) != shape(y) or x[0] != y[0] or len(x) != len(y): return False
            if free(x):
                ways = orders(x, y)
                if len(ways) > 1 and now: later = ((x, y), later); continue
                shown.add((id(x), id(y))); trail.append((0, id(x), id(y)))
                for k, w in enumerate(ways):
                    n = len(trail); rest = todo
                    for z in reversed(w): rest = (z, rest)
                    if k == len(ways) - 1: todo = rest; break
                    if go(rest, later): return True
                    undo(n)
                if not ways: return False
            else:
                shown.add((id(x), id(y))); trail.append((0, id(x), id(y)))
                for a, b in reversed(list(zip(x[1:], y[1:]))):
                    if isinstance(a, tuple) and a and isinstance(a[0], str): todo = ((a, b), todo)
                    elif a != b: return False
        return True
    def apart(x, y, out, seen):
        """the smallest pairs that do not fit"""
        if fit(x, y) or (id(x), id(y)) in seen: return
        seen.add((id(x), id(y))); p, q = parts(x) if x[0] not in LEAF else [], parts(y) if y[0] not in LEAF else []
        if x[0] == y[0] and len(p) == len(q) and p:
            best = min(itertools.permutations(range(len(q))), key=lambda o: (sum(not fit(p[i], q[j]) for i, j in enumerate(o)), sum(p[i][0] != q[j][0] for i, j in enumerate(o)))) if free(x) else range(len(q))
            if any(not fit(p[i], q[j]) for i, j in enumerate(best)):
                for i, j in enumerate(best): apart(p[i], q[j], out, seen)
                return
        out.append((x, y))
    if where is not None: seen = set(); [apart(a, b, where, seen) for a, b in zip(A, B)]
    if len(A) != len(B) or not all(fit(a, b) for a, b in zip(A, B)): return None
    todo = None
    for z in reversed(list(zip(A, B))): todo = (z, todo)
    return dict(M) if go(todo) else None


def size(L):
    S = set()
    def f(x):
        if id(x) in S or not isinstance(x, tuple): return
        S.add(id(x)); [f(y) for y in x]
    for x in L: f(x)
    return len(S)


def places(x, S):
    if isinstance(x, tuple) and x:
        if x[0] in LEAF: S.add(x)
        else: [places(y, S) for y in x]
    return S


# ---- iOS's module in doubles, a half only where a comparison reads one: what the live programs are held against (test 1), written from the module, not from the program
sat = lambda x: min(max(x, 0.), 1.); H = lambda x: m.fast(x, True); S32 = lambda x: m.fast(x, False)


def module(k, U, h, M, c, p, step, s1=0.92138671875, s2=1.0859375, lim=1.0859375):
    hx, hy = U[0], U[1]; ax, ay = abs(p[0]), abs(p[1]); sg = (1 if p[0] >= 0 else -1, 1 if p[1] >= 0 else -1); K = BLOCK['80d4bb']
    if k == 'b20a27': qx, qy = H(ax - hx), H(ay - hy); d = max(qx, qy); n = (1., 0.) if qx > qy else (0., 1.)
    else:
        r = abs(U[10]); e = r * K[52]; w = e + (r - e) * max(U[8], U[9]); qx, qy = ax - hx + w, ay - hy + w; tx, ty = max(0, (ax - hx + e) / e), max(0, (ay - hy + e) / e); L = math.hypot(tx, ty); hi = max(tx, ty); t = 0 if hi == 0 else sat(min(tx, ty) / hi)
        q = (((K[57] - t * K[56]) * t + K[77]) * t + K[78]) * t + K[79]; far = L + 1 - 1 / (1 - t * t * sat(L) * q); near = math.hypot(max(0, tx * K[52] + K[53]), max(0, ty * K[52] + K[53])) * K[58] + K[59]; a, b = far + (near - far) * U[8], far + (near - far) * U[9]; g = 1 if ty > tx else -1
        zx, zy = max(0, qx), max(0, qy); l = math.hypot(zx, zy); u = (zx / l, zy / l) if l > 0 else (0, 0); n = u if u[0] + u[1] > 0 else (1., 0.) if qx > qy else (0., 1.); d = min(max(qx, qy), 0) + e * (a + (b - a) * sat(.5 - g + g * t) - 1)
    unit = lambda v: (v[0] / math.hypot(*v), v[1] / math.hypot(*v)); e = unit((p[0], p[1] * hx / hy)); n = unit([a * z + (b - a * z) * U[3] for a, z, b in zip(n, sg, e)]); N = unit((U[4] * n[0] + U[5] * n[1], U[6] * n[0] + U[7] * n[1])); dot = h[3] * N[0] + h[4] * N[1]; X = -d - h[11]; fw = max(step, 1e-4)
    def rim(w, a, soft, sign): q = sat(X / w); f = 1 - q if soft is None else (1. if q < 1 else 0.) * (1 - soft) + (1 - q) * soft; return sat(X / fw + .5) * f * sat((w - X) / fw + .5) * sat((sign * dot - a) / max(1 - a, 1e-4))
    r = rim(h[0], h[1], h[10], 1), rim(h[5], h[6], h[10], -1), rim(h[12], h[13], None, 1), rim(h[15], h[16], None, -1); r = [a / max(b + 1 - b * a, 1e-4) for a, b in zip(r, (h[2], h[7], h[14], h[17]))]; A = (r[0] + r[2]) * h[23] + (r[1] + r[3]) * h[27]
    e = [x * s2 for x in c[:3]] + [c[3]]; u = [x / max(c[3], 1e-4) for x in e[:3]]; o = [M[0][j] * u[0] + M[1][j] * u[1] + M[2][j] * u[2] + M[3][j] * c[3] + M[4][j] for j in range(4)]; al = sat(o[3]); v = [x * al * A for x in o[:3]]; al *= A
    v = [min(max(x / max(al, 1e-4), -.75), lim) * al for x in v]; return [s1 * (v[j] + (1 - al) * e[j]) for j in range(3)] + [al + (1 - al) * c[3]], r


def draw(rnd, common, i):
    """a pixel near the edge of a random box, with random constants, or with those that never changed in the recorded draws"""
    u = rnd.uniform; U = [S32(u(30, 200)), S32(u(30, 200)), 0., 0. if common or i % 2 else rnd.choice((.25, .5, 1.))]; a = u(0, 6.28); U += [S32(math.cos(a)), S32(-math.sin(a)), S32(math.sin(a)), S32(math.cos(a)), rnd.choice((0., .5, 1.)), rnd.choice((0., .5, 1.)), S32(u(8, 19)) * rnd.choice((-1, 1)), 0.]
    h = [u(1, 3), u(-.9, .6), u(0, 3), u(-1, 1), u(-1, 1), u(1, 3), u(-.9, .6), u(0, 3), 0, 0, u(0, 1), u(0, .5), u(4, 10), u(-.9, .6), u(0, 12), u(4, 10), u(-.9, .6), u(0, 12), 0, 0] + [u(0, 1) for _ in range(12)]; h = [H(x) for x in h]
    if common: [h.__setitem__(int(q[1:]), float(v)) for q, v in COMMON.items() if q[0] == 'h']
    M = [[H(u(-.5, 1.5) * (.1 if q == 4 else 1)) for _ in range(4)] for q in range(5)]; a = rnd.randint(1, 255) / 255; c = [S32(rnd.randint(0, 255) / 255 * a) for _ in range(3)] + [S32(a)]; e = rnd.randrange(3); near = lambda: u(0, 2 if common and i % 3 else 7)
    p = [U[0] - near() if e != 1 else u(0, U[0] - 8), U[1] - near() if e else u(0, U[1] - 8)]; return U, h, M, c, [S32(x * rnd.choice((-1, 1))) for x in p], S32(u(.3, 1.5))


def names(U, h, M, c, p, step, s1=0.92138671875, s2=1.0859375, lim=1.0859375):
    def env(x):
        if x[0] == 'dx': return step
        if x[0] == 'dy': return 0.
        n = x[1]; return {'px': p[0], 'py': p[1], 's148': s1, 's150': s2, 'lim.0': lim}[n] if n in ('px', 'py', 's148', 's150', 'lim.0') else c[int(n[2:])] if n[0] == 'c' else M[int(n[1])][int(n[3:])] if n[0] == 'm' else (U if n[0] == 'f' else h)[int(n[1:])]
    return env


def far(k, E, n=400, common=False, seed=11):
    """how far the program's four numbers lie from the module's, at worst; in how many cases a rim shows"""
    rnd = random.Random(seed); w = 0; rim = 0
    for i in range(n): z = draw(rnd, common, i); o, r = module(k, *z); v = [value(x, names(*z)) for x in E]; w = max([w] + [abs(a - b) if b == b else 9 for a, b in zip(o, v)]); rim += max(r) > .05
    return w, rim


def tests():
    ok = []; N = {}; good = lambda b, t: (ok.append(bool(b)), print('%s %s' % ('  ' if b else 'NO', t))); s = reader()
    for k in ('b20a27', '80d4bb'):
        N[k], un = named(k); w, rim = far(k, N[k]); good(w < 6e-4 and rim > 100, '1. %s, iOS\'s live program on numbers against its module: 400 cases, %d with a rim, all four channels, at worst %.5f off (half a step of a half near 1 is .0005)' % (k, rim, w))
        print('      groups not read (inputs, tile, a number through a half and back, waits, output); what they bring was given its name by hand: %s' % ', '.join(str(i) for i, _ in un)); S = set(); [places(x, S) for x in N[k]]; good(not any(q[0] in ('in', 's') for q in S), '   every place it reads has a name: %d names and numbers' % len(S))
        F = few(s, N[k]); rnd = random.Random(3); d = 0
        for i in range(200): z = draw(rnd, True, i); e = names(*z); d += any(value(a, e) != value(b, e) and value(a, e) == value(a, e) for a, b in zip(N[k], F))
        good(d == 0, '2. %s with what never changed left out: %d of 200 cases give another number' % (k, d)); M = match(F, F); good(M and all(a == b for a, b in M.items()), '   and it matches itself, place for place: %d places' % len(M or {})); good(match(N[k], F) is None, '   the whole one and this one are told apart')
        turn = lambda x: ('v', {'h23': 'h27', 'h27': 'h23'}.get(x[1], x[1])) if x[0] == 'v' else x; M = match(F, [rebuild(s, x, turn) for x in F]); good(M is not None and M.get(('v', 'h23')) == ('v', 'h27'), '   colours A and B exchanged: seen in the map of places')
        # one rounding less or one more, anywhere
        X = {}
        def walk(x):
            if isinstance(x, tuple) and x and id(x) not in X: X[id(x)] = x; [walk(y) for y in x]
        [walk(x) for x in F]; at = [x for x in X.values() if x[0] in ('f', 'h') and len(x) == 2 and isinstance(x[1], tuple) and x[1][0] in ('+', '*')]; rnd = random.Random(1); miss = 0; some = rnd.sample(at, 60)
        for x in some:
            memo = {}
            def other(y):
                if not (isinstance(y, tuple) and y): return y
                if id(y) not in memo: r = tuple(other(z) for z in y); memo[id(y)] = ('h' if y[0] == 'f' else 'f', *r[1:]) if y is x else r
                return memo[id(y)]
            miss += match(F, [other(y) for y in F]) is not None
        good(miss == 0, '3. %s: a half for an f32 or the other way round at one of %d places of %d: %d not seen' % (k, len(some), len(at), miss))
        # a constant part in one shared register of ours is seen for what it is, and a part a pixel has a hand in is not taken for one
        flatF = [flat(x) for x in F]; X = {}; [walk(x) for x in flatF]; con = [x for x in X.values() if x[0] == 'u' and all(q[0] == 'n' or q[1][:2] not in ('px', 'py', 'c.') for q in places(x, set()))]; pix = [x for x in X.values() if x[0] == 'u' and x not in con]
        def one(x):
            memo = {}
            def f(y):
                if not (isinstance(y, tuple) and y): return y
                if id(y) not in memo: memo[id(y)] = ('s', 199, 'f32') if y is x or y == x and y[0] == 'u' else y if y[0] in LEAF else tuple(f(z) for z in y)
                return memo[id(y)]
            return [f(y) for y in flatF]
        good(con and pix and all((match(F, one(x)) or {}).get(('s', 199, 'f32')) == x for x in con) and all(match(F, one(x)) is None for x in pix), '   a reciprocal of constants alone in one shared register: %d such, each found; of what a pixel has a part in: %d, none taken' % (len(con), len(pix)))
    # what the readings are worth: each taken otherwise must spoil the program
    global dec
    right = s.m.dec
    def with_(change):
        def d(g):
            z = right(g); return change(z) if 'fwd' in z and z.get('hand') else z
        out = []
        for k in ('b20a27', '80d4bb'):
            q = reader(); q.m.dec = d
            try: out.append('%.2f off' % far(k, named(k, s=q)[0], 60)[0])
            except (m.No, ValueError, KeyError, TypeError, OverflowError) as e: out.append('not read (%s)' % str(e)[:40])
        m.dec = right; return out
    for t, c in (('the value handed on beside goes to the other place', lambda z: {**z, 'place': 1 - z['place']}), ('nothing is handed on beside', lambda z: {q: v for q, v in z.items() if q not in ('hand', 'place')}), ('another operand is handed on', lambda z: {**z, 'hand': 'A' if z['hand'] != 'A' else 'C'})):
        o = with_(c); good(all(not x.startswith('0.0') for x in o), '4. if %s: %s' % (t, ', '.join(o)))
    print('TESTS PASSED' if all(ok) else 'NOT PASSED'); return not all(ok)


# ---- the package and its bar
def dump(p):
    import gencapnext; return gencapnext.dump(p)


def ours(words, s, inputs=4, picture=True):
    """a program of ours as its four halves over places; the tile's picture comes into R0 to R3 [seen in every capture with this HEAD]"""
    Q, un = items(s, words)
    if picture: t = next(i for i, x in enumerate(Q) if x[0] == 'tile'); Q[t + 1:t + 1] = [('fill', (z, 600 + z), 90) for z in range(4)]
    sure = {('flag',): True}; asked = []                                          # the draw's flag 0, as in iOS's expression
    while 1:
        try: return s.run(Q, sure)[0], un, asked
        except s.Fork as f:
            # the draw's limits, in the order they are asked: the first above 0, the second not. Another condition is not for this reader
            q = f.args[0]
            if q[:2] != ('cmp', 'gt') or q[3] != s.ZERO or q[2][0] not in ('in', 's') or len(asked) > 1: raise m.No('a jump on %s' % s.show(q, 4))
            sure[q] = not asked; asked.append(q)


def put(x):
    """a constant expression in words"""
    t = x[0]
    if t in LEAF: return str(x[1])
    if t == 'k': return str(KV.get(x[1], 'k%d' % x[1]))
    if t == '+': return '(' + ' '.join(('- ' if n else '+ ') + put(z) for z, n in x[1]).lstrip('+ ') + ')'
    if t == '*': return ' '.join(map(put, x[1]))
    if t in ('max', 'min'): return '%s(%s)' % (t, ', '.join(map(put, x[1])))
    if t == 'u': return '%s(%s)' % ('rsq' if 17 in x[1] else 'rcp', put(x[2]))
    return {'f': '', 'neg': '-'}.get(t, t) + '(%s)' % ', '.join(put(y) if isinstance(y, tuple) else str(y) for y in x[1:])


def hold(p, M):
    """the numbers of iOS's program at the places of ours that stand for them: how many of how many; only shared registers can be looked at"""
    import gencapnext; n = {b[1]: struct.unpack('<I', struct.pack('<f', a[1]))[0] for b, a in M.items() if a[0] == 'n' and b[0] == 's' and b[2] == 'f32'}; return gencapnext.hold(p, n) if n else True, len(n), sum(a[0] == 'n' for a in M.values())


PRESS = [('h2', 'c.0'), ('h7', 'c.1'), ('h14', 'c.2'), ('h17', 'c.3')]
def pressed(s): return [s.terms('h', [(('v', r), ('u', (), ('max', (('n', TINY), s.terms('f32', [(s.neg(('v', c)), ('v', r))], (s.terms('f32', [], (s.ONE, ('v', c))),))))))]) for c, r in PRESS]
def picked(v): x, y, a, b, c, d = v; f = lambda q: m.fast(q, True); return [f((0. if a > x else 1.) * b), f((0. if b >= y else 1.) * c), f((0. if c <= x else 1.) * d), f(S32(d + y) * x if S32(d + y) > 0 else a)]


PRED = """Frozen before the run.
CONTROL: ctl_all has, word for word, the program capmat's `all` has. If not, nothing is said.
THE READER and what it stands on:
%(reader)s
Both live programs are read from beginning to end (float groups, reciprocals and roots, jumps); for that it takes five readings that NO capture of ours has shown yet:
  R1  a group can hand its result to the next one and an operand beside it (bit 54 clear with bits 5, 8, 18: which operand, bits 73 and 76; which place, bit 67);
  R2  a result without bit 18 goes to a third place, X, and operands of the bank 1, 0 with the third bit read it;  R3  a reciprocal takes its operand from X with bits 27 and 29 and puts its result there with 23 and 26;
  R4  bit 30 is the 16 of a reciprocal's result register;  R5  bits 13, 45 and 49: a sum that also asks whether it is above 0.
Its tests, before this run, on iOS's two live programs, which say that these readings together are right for those two:
%(tests)s
  So iOS's roundings are KNOWN: halves are the two distances of b20a27 and the largest of 80d4bb's, every product and sum of the matrix, the overlay's alpha, the sum that the discard asks, and the four results. All else is f32.
WHAT IS ASKED:
  1. b_v, b_k, c_v, c_k: is one of the two forms of b20a27, one of 80d4bb, iOS's calculation for draws with the common constants? GOOD: all four halves are iOS's expressions with these constants put in, every rounding, one place of
     ours for each of iOS's constants (a shared register of ours may stand for what iOS's program makes of the draw's constants alone: the reader says what it must hold, and our block of constants would have to), iOS's numbers in the shared registers that stand for numbers, and no group of ours unread but those that fetch (inputs, tile, output, waits).
     The constants put in are conditions of each draw: w1 = w2 = 1, c1 = c2 = 0, light (0, -1), inset 0, flag 0, f3 = 0, limits (> 0, 0). A draw that differs gets the vendor's program. And WITHOUT THE DISCARD: that a picture is the
     same without it holds only where the scales are 1.0859375 and 0.92138671875 (SOLVER-NOTES): a condition too.
  2. b_all, rim, press, pick: do R1 to R5 hold in programs of our own? b_all: the same bar, against iOS's whole expression (its discard left out by the reader). rim: iOS's first rim. press: four times r / max(c + 1 - c r, .0001),
     four different halves c. pick: on numbers, 300 cases, each of its four values, for one order of the six inputs. A reading counts as decoded only if captures of ours show it, with three values or more (a bit: with both), and
     every one of them agrees; a reading that no capture shows stays a reading.
A form that is not good is reported, not repaired; a second reader, if one is written, is named so. A good form is not proven: that takes a picture beside iOS's program.
EXPECTED: b_k and c_k good, or off by how a sum of three is rounded; b_v and c_v lose a rounding somewhere; press has R1; rim has R3.
"""
PRED2 = """Frozen before the run. It follows caprims, which ran on 2026-12-24 at 15:05: by its frozen reader (commit a504168) NO form of the two programs was good; `press` alone was. That stands.
WHAT CAPRIMS TAUGHT, read by the reader below, which was written after its captures were seen (compares under a condition, products of two pairs; what differs is named by the smallest places):
  b_all, b20a27 whole: with the overlay's strength (r3 + r1) A + (r4 + r2) B taken as one place, all four channels are iOS's expressions, the branch on the limit and the matrix among them. The strength is not: the v form asks for
  halves of the unit normal, of the two sums and of itself that iOS's program leaves out.   b_k: its strength is iOS's but for (w - x) / fw + .5 of the first two rims: the width written as 1.0 was multiplied out. Its matrix is
  grouped otherwise, and without the branch the vendor joins y a + (1 - a) e into (y - e) a + e.   c_k: the distance, the corner's polynomial in it, is iOS's expression; the normal, chosen in a nest of `?`, came as whole-number
  groups that are not read.   So here: roundings of k, the matrix of v, the width out of its register, the branch or `precise`, and the normal chosen between finished vectors (c_alt: by two `?` of numbers).
CONTROL: ctl_all has, word for word, the program capmat's `all` has. If not, nothing is said.
THE READER and what it stands on:
%(reader)s
Its tests on iOS's two live programs, before this run:
%(tests)s
WHAT IS ASKED: is one form of b20a27 (b_*), one of 80d4bb (c_*), iOS's calculation for draws with the common constants? GOOD: all four halves are iOS's expressions with these constants put in, every rounding, one place of ours
  for each of iOS's constants (a shared register of ours may stand for what iOS's program makes of the draw's constants alone: the reader says what it must hold), iOS's numbers in the shared registers that stand for numbers.
  Conditions of each draw: w1 = w2 = 1, c1 = c2 = 0, light (0, -1), inset 0, flag 0, f3 = 0, limits (> 0, 0), scales 1.0859375 and 0.92138671875 (for the discard that is left out). A draw that differs gets the vendor's program.
A form that is not good is reported with the smallest places where it differs, not repaired. A good form is not proven: that takes a picture beside iOS's program.
EXPECTED: b_two and b_if good; b_pre perhaps. c_* likewise, if the corner's choice now comes as iOS's.
"""
PRED3 = """Frozen before the run. It follows caprims2, which ran on 2026-12-24 at 15:13: by its frozen reader (commit 0f832ab) NO form was good. That stands.
WHAT CAPRIMS2 TAUGHT, by the reader below, which now knows one more order of the jumps' marks (if .. join; for want of it _if was not read at first) and the bit that is the 128 of a
  shared register's number (bit 64, seen for 128 and 130): b_if, b_two and c_if are iOS's expression in all four channels but for ONE kind of
  place, twice in each: in (r3' + r1) and (r4' + r2), where r3' = rcp r3, iOS's program rounds the last product of r1 (r2)
  before the sum, for there it is multiplied by a reciprocal that is 1; ours makes that product and the sum in one step. With just these two products rounded in the captured expressions, the same reader says: %(again)s.
  The corner's choice is iOS's now, both ways of writing it. _if is the shortest: 315 and 447 words.
CONTROL: ctl_all has, word for word, the program capmat's `all` has. If not, nothing is said.
THE READER and what it stands on:
%(reader)s
Its tests on iOS's two live programs, before this run:
%(tests)s
WHAT IS ASKED: does b_m or b_s give iOS's b20a27, c_m or c_s iOS's 80d4bb, for draws with the common constants? GOOD: as in caprims2: all four halves iOS's expressions, every rounding, one place for each constant, iOS's numbers in
  the shared registers that stand for numbers; what other registers must hold is said. The conditions of each draw are caprims2's.
IF NONE IS GOOD no fourth package follows: the two steps are parted by hand in _if (a product and a sum for each), as blurfrag's eight groups were; this is said here so that it is no afterthought. A good form is not proven: that takes a picture.
EXPECTED: one of the two ways works, for both programs alike.
"""
README = """caprims (written by pvr/sh/gencaprims.py, NOT run). Own GLSL, %%(n)d fragment programs with a small vertex program, one job.
COMPILE ONLY, nothing is submitted: pipelines are compiled and one draw is recorded, then the process ends. vkQueueSubmit is in neither push/captri nor push/captri_fstop (checked at build).
What for: iOS's four rims (fixed_frag b20a27 and 80d4bb), 1.46 and 1.47 %%%% of run1's binds, and five readings of the live programs that no capture of ours has shown.
Needs what capfull had. Without it a shader says FAIL .. -8 and the list goes on.
Per job: "RESULT LIST ... ok=%%(n)d bad=0". A hang ends the job with exit 124 and runcap.py stops.
Check without the phone:  python3 pvr/sh/runcap.py $PVRSP/%(d)s --list
Run (coordinator only: iOS off, phone lock taken and PHONE-STOP moved aside as in AGENTS.md):
  export ANDROID_SERIAL=172.19.5.82:5555 PVRSP=/Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17
  (cd $PVRSP/%(d)s && shasum -a 256 -c pred.sha256) && python3 pvr/sh/runcap.py $PVRSP/%(d)s --phone /data/local/tmp/smelt%(d)s
Time: about %%(sec)d s.
After the run:  grep -l "OWN masks" out/*.out | wc -l  must print %%(n)d
"""


def main(d, second=0):
    d = os.path.abspath(d); t = open(os.environ['RIMS_TESTS']).read()
    if not t.strip().endswith('TESTS PASSED'): raise SystemExit('RIMS_TESTS: a file with the output of `tests`, passed')
    cc.keep(); L = [dict(cc.S[0])] + [shaders, shaders2, shaders3][second](); marks = {x['name']: x.pop('marks') for x in L if 'marks' in x}; cc.shaders = lambda: L; cc.README = README.replace(', and five readings of the live programs that no capture of ours has shown', '; package %d, after caprims' % (second + 1)) % {'d': os.path.basename(d)} if second else README % {'d': os.path.basename(d)}; cc.PRED = [PRED, PRED2, PRED3][second] % {'again': os.environ.get('RIMS_AGAIN', ''), 'reader': '\n'.join('  %s  %s' % (sha(p), os.path.basename(p)) for p in READER), 'tests': '\n'.join('  ' + l for l in t.rstrip().split('\n'))}; cc.main(d); note = []
    for n, k in marks.items():
        q = '%s/push/tex/%s/tri.frag.spv' % (d, n); b = mark_these(open(q, 'rb').read(), k); open(q, 'wb').write(b); import glob, subprocess
        subprocess.run([glob.glob(os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/shader-tools/*/spirv-val'))[0], '--target-env', 'vulkan1.1', q], check=True); note.append('MODULE %s %s, marks on %s' % (n, sha(q), ', '.join(k)))
    if note: open(d + '/pred.txt', 'a').write('\n'.join(note) + '\n'); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(d + '/pred.txt'))
    print(open(d + '/pred.sha256').read().strip())


def new(words):
    """which of the readings R1 to R5 stand in a program: {reading: its values}"""
    C = collections.defaultdict(collections.Counter)
    for g in m.groups(words):
        if g == m.END: break
        if m.isf(g):
            try: d = dec(g)
            except m.No: continue
            if 'fwd' in d and 'hand' in d: C['R1'][d['hand'], d['place']] += 1
            if d.get('fwd') == (5, 8): C['R2 to X'][d['D'][0]] += 1
            for q in 'ABC':
                if q in d and d[q][0] == 'X': C['R2 from X'][q, d[q][1]] += 1
            if d['op'] == 'add' and d.get('test'): C['R5'][1] += 1
            if d['op'] == 'set': C['set'][d['cond'], d['inv']] += 1
        elif g[0] & 0x7f == 0x1a and len(g) <= 2: x = g[0]; C['R3 from X, to X'][x >> 27 & 1, x >> 23 & 1] += 1; C['R4'][x >> 30 & 1] += 1
    return {k: dict(v) for k, v in C.items()}


def parted(E):
    """ours of caprims2 with the last step made iOS's: in each sum of rim 1 or 2 and a pressed rim, the rim's last product is rounded before it is added"""
    memo = {}; n = [0]; keep = []
    def rcp(z): return z[0] == '*' and any(q[0] == 'u' for q in z[1])
    def f(x):
        if not isinstance(x, tuple) or not x: return x
        if id(x) not in memo:
            y = tuple(f(q) for q in x)
            if y[0] == 'f' and y[1][0] == '+' and len(y[1][1]) == 2:
                (p, i), (q, j) = y[1][1]; p, i, q, j = (p, i, q, j) if p[0] == '*' else (q, j, p, i)
                if p[0] == '*' and q[0] == 'f' and rcp(q[1]) and not rcp(p) and any(z[0] == 'sat' for z in p[1]): y = ('f', ('+', ((q, j), (('f', p), i)))); n[0] += 1
            memo[id(x)] = y; keep.append(x)
        return memo[id(x)]
    return [f(x) for x in E], n[0]


def judge(name, words, s, path=None):
    """-> (good, what is said)"""
    import itertools
    try:
        E, un, asked = ours(words, s, picture=name not in ('rim', 'press', 'pick')); tail = '; not read: %s' % (', '.join(str(i) for i, _ in un) or 'none')
        if name == 'pick':
            S = set(); [places(x, S) for x in E]; S = sorted(S); rnd = random.Random(2)
            if len(S) != 6: return False, '%d inputs, not 6: %s%s' % (len(S), [s.show(x, 8) for x in E], tail)
            C = [[S32(rnd.choice((-1, 0, .25, .5, 1)) if i % 2 else rnd.uniform(-2, 2)) for _ in range(6)] for i in range(300)]; W = [picked(v) for v in C]
            for o in itertools.permutations(range(6)):
                if all([value(x, lambda q: v[o[S.index(q)]]) for x in E] == w for v, w in zip(C, W)): return True, 'as its source says, in 300 cases%s' % tail
            return False, 'no order of the inputs gives its source: %s%s' % ([s.show(x, 8) for x in E], tail)
        if name == 'rim': r = named('b20a27', last=[('R', 14, 'f32')], s=s)[0][0]; A, E = [('h', r[1])], E[:1]
        elif name == 'press': A = pressed(s)
        elif name == 'b_all': A = named('b20a27', s=s)[0]
        else: A = few(s, named({'b': 'b20a27', 'c': '80d4bb'}[name[0]], s=s)[0])
        W = []; M = match(A, E, where=W)
        if M is None:
            one = [match([a], [b]) is not None for a, b in zip(A, E)]; return False, 'another expression; by itself each channel is iOS\'s: %s; calculations %d, iOS\'s %d%s\n      ours %s\n      iOS\'s %s' % (one, size(E), size(A), tail, s.show(E[0], 9)[:400], s.show(A[0], 9)[:400]) + ''.join('\n      differs: iOS\'s %s   ours %s' % (s.show(a, 5)[:150], s.show(b, 5)[:150]) for a, b in W[:12])
        h, a, b = hold(path, M) if path else (True, 0, 0); return h, "%s; %d places, %d numbers, %d of them looked at in the block: %s%s" % ('the same expressions', len(M), b, a, h, tail) + ''.join('\n      %s%d%s must hold %s' % ({'s': 'S', 'in': 'L'}[q[0]], q[1], {'lo': 'l', 'hi': 'h'}.get(q[2], ''), put(x)) for q, x in sorted(M.items(), key=str) if x[0] not in LEAF)
    except (m.No, s.Fork, ValueError, KeyError, IndexError, StopIteration) as q: return False, 'not read: %s' % str(q)[:300]


def read(d):
    import learn
    t = open(d + '/pred.txt').read(); out = d + '/out/%s.va.ta3d'
    if open(d + '/pred.sha256').read().split()[0] != sha(d + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    if any(sha(p) not in t for p in READER): raise SystemExit('the reader is not the frozen one')
    ctl = dump(out % 'ctl_all') == [x for g in learn.program(P + '/capmat/out/all.va.ta3d') for x in g]; print('CONTROL word for word: %s' % ctl)
    if not ctl: print('NOTHING IS SAID'); return 1
    s = reader()
    for x in shaders3() if 'It follows caprims2,' in t else shaders2() if 'It follows caprims,' in t else shaders():
        try: w = dump(out % x['name'])
        except (OSError, StopIteration, KeyError) as e: print('%s: no program: %r' % (x['name'], e)); continue
        g, say = judge(x['name'], w, s, out % x['name']); print('%-6s %3d words: %s: %s\n      readings that stand in it: %s' % (x['name'], len(w), 'GOOD' if g else 'NOT GOOD', say, new(w)))
    return 0


if __name__ == '__main__':
    A = sys.argv[1:]
    if A == ['tests']: sys.exit(tests())
    if len(A) == 2 and A[0] == 'read': sys.exit(read(os.path.abspath(A[1])))
    if len(A) == 2 and A[0] == 'second': sys.exit(main(A[1], 1))
    if len(A) == 2 and A[0] == 'third': sys.exit(main(A[1], 2))
    if len(A) != 1 or A[0] == 'read': raise SystemExit(__doc__)
    sys.exit(main(A[0]))
