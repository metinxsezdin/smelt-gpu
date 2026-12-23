"""A small interpreter for the SPIR-V of the learn rounds' own fragment shaders: what a captured program must compute (fdec.py compares the two).

run(module, env) -> {location: [values]}. env gives inputs (location, component) and builtins, uniform bytes by binding, textures as functions of the coordinate, and the
colours read in place. Floats are rounded to the width of their type at every operation. Derivatives are those of env.deriv: the inputs are linear in x and y, so the
shader runs three times (here, one pixel right, one down) and a derivative is the difference, as on a quad. Anything not in the list raises Unknown."""
import hashlib, math, struct, sys


class Unknown(Exception): pass


def f32(x):
    try: return struct.unpack('<f', struct.pack('<f', x))[0]
    except OverflowError: return math.copysign(math.inf, x)


def f16(x):
    if x != x or math.isinf(x): return x
    try: return struct.unpack('<e', struct.pack('<e', x))[0]
    except OverflowError: return math.copysign(math.inf, x)


class Module:
    def __init__(self, path):
        w = struct.unpack('<%dI' % (len(d := open(path, 'rb').read()) // 4), d)
        if w[0] != 0x07230203: raise Unknown('not SPIR-V')
        self.ins, i = [], 5
        while i < len(w): n = w[i] >> 16; self.ins.append((w[i] & 0xffff, w[i + 1:i + n])); i += n
        self.type, self.const, self.dec, self.mdec, self.var, self.ext, self.code, self.at = {}, {}, {}, {}, {}, set(), [], {}
        for op, a in self.ins:
            if op == 71: self.dec.setdefault(a[0], {})[a[1]] = a[2] if len(a) > 2 else True          # OpDecorate
            elif op == 72: self.mdec.setdefault((a[0], a[1]), {})[a[2]] = a[3] if len(a) > 3 else True
            elif op == 11: self.ext.add(a[0])
            elif 19 <= op <= 39: self.type[a[0]] = (op, a[1:])
            elif op in (41, 42): self.const[a[1]] = op == 41
            elif op == 43:
                k, x = self.type[a[0]]; v = a[2]
                self.const[a[1]] = struct.unpack('<f', struct.pack('<I', v))[0] if k == 22 and x[0] == 32 else struct.unpack('<e', struct.pack('<H', v & 0xffff))[0] if k == 22 else v - (1 << 32) if k == 21 and x[1] and v >> 31 else v
            elif op == 44: self.const[a[1]] = [self.const[x] for x in a[2:]]
            elif op == 46: self.const[a[1]] = self.zero(a[0])
            elif op == 59 and not self.code: self.var[a[1]] = (a[0], a[2])
            if op == 54 or self.code: self.code.append((op, a))
        for k, (op, a) in enumerate(self.code):
            if op == 248: self.at[a[0]] = k

    def zero(self, t):
        k, x = self.type[t]
        return [self.zero(x[0]) for _ in range(x[1])] if k == 23 else 0.0 if k == 22 else 0 if k == 21 else False

    def width(self, t):
        k, x = self.type[t]
        return self.width(x[0]) if k == 23 else x[0] if k == 22 else 0


def each(f, *v): return [each(f, *z) for z in zip(*v)] if isinstance(v[0], list) else f(*v)


def sdiv(a, b): return a / b if b else math.nan if a == 0 or a != a else math.copysign(math.inf, a) * math.copysign(1, b)


EXT = {4: abs, 5: abs, 8: math.floor, 10: lambda x: x - math.floor(x), 31: lambda x: math.sqrt(x) if x >= 0 else math.nan, 32: lambda x: 1 / math.sqrt(x) if x > 0 else math.inf if x == 0 else math.nan,
       37: lambda a, b: b if a != a else a if b != b else min(a, b), 40: lambda a, b: b if a != a else a if b != b else max(a, b), 43: lambda x, l, h: min(max(x, l), h), 46: lambda a, b, t: a * (1 - t) + b * t,
       48: lambda e, x: 0.0 if x < e else 1.0, 50: lambda a, b, c: a * b + c}
BIN = {129: lambda a, b: a + b, 131: lambda a, b: a - b, 133: lambda a, b: a * b, 136: sdiv}
CMP = {180: lambda a, b: a == b, 182: lambda a, b: a != b and a == a and b == b, 184: lambda a, b: a < b, 186: lambda a, b: a > b, 188: lambda a, b: a <= b, 190: lambda a, b: a >= b, 170: lambda a, b: a == b, 171: lambda a, b: a != b,
       166: lambda a, b: a or b, 167: lambda a, b: a and b, 164: lambda a, b: a == b, 165: lambda a, b: a != b}


def run(m, env):
    quad = [None, None, None]                                     # the values of every derivative operand: here, right, below
    need = any(op in (207, 208, 209) for op, _ in m.code)
    if need:
        for q in (1, 2): quad[q] = {}; _run(m, env.moved(q), quad[q], None)
    return _run(m, env, None, quad if need else None)


def _run(m, env, record, quad):
    v = dict(m.const); mem = {}; k = 0; prev = cur = None
    def rnd(t, x): w = m.width(t); return each(f32 if w == 32 else f16, x) if w else x
    def place(p): return p if isinstance(p, tuple) else (p,)
    def uniform(var, path):
        t = m.type[m.type[m.var[var][0]][1][1]]; tid = m.type[m.var[var][0]][1][1]; off = 0; b = m.dec[var][33]
        for x in path:
            k_, a = m.type[tid]
            if k_ == 30: off += m.mdec[tid, x][35]; tid = a[x]
            elif k_ == 23: tid = a[0]; off += x * {32: 4, 16: 2, 8: 1}[m.type[tid][1][0]]
            elif k_ == 24: tid = a[0]; off += 16 * x
            else: raise Unknown('uniform path')
        def leaf(tid, off):
            k_, a = m.type[tid]
            if k_ == 23: s = {32: 4, 16: 2, 8: 1}[m.type[a[0]][1][0]]; return [leaf(a[0], off + i * s) for i in range(a[1])]
            n = a[0] // 8; d = env.uniform(b, off, n); return struct.unpack('<' + {2: 'e', 4: 'f'}[n], d)[0] if k_ == 22 else int.from_bytes(d, 'little')
        return leaf(tid, off)
    def load(p):
        base, path = place(p)[0], place(p)[1:]; cls = m.var[base][1] if base in m.var else 7
        if cls == 2: return uniform(base, path)
        if cls == 0: return ('image', m.dec[base].get(33), m.dec[base].get(43))
        if base not in mem:
            if cls != 1: raise Unknown('load of an unwritten variable')
            d = m.dec[base]; t = m.type[m.type[m.var[base][0]][1][1]]; n = t[1][1] if t[0] == 23 else 0
            get = (lambda c: env.position(c)) if d.get(11) == 15 else (lambda c: env.input(d[30], c)) if 30 in d else None
            if get is None: raise Unknown('builtin %s' % d.get(11))
            mem[base] = [get(c) for c in range(n)] if n else get(0)
        x = mem[base]
        for i in path: x = x[i]
        return x
    def store(p, x):
        base, path = place(p)[0], place(p)[1:]
        if not path: mem[base] = x; return
        t = m.type[m.type[m.var.get(base, (m.local.get(base) if hasattr(m, 'local') else None, 0))[0]][1][1]] if base not in mem else None
        if base not in mem: mem[base] = [0.0] * t[1][1]
        mem[base] = list(mem[base]); mem[base][path[0]] = x
    m.local = {}
    while True:
        op, a = m.code[k]; k += 1
        if op in (54, 247, 246, 8, 317, 3, 5): continue
        if op == 248: prev, cur = cur, a[0]; continue
        if op == 59: m.local[a[1]] = a[0]; continue
        if op == 249: k = m.at[a[0]]; continue
        if op == 250: k = m.at[a[1] if v[a[0]] else a[2]]; continue
        if op in (253, 56): break
        if op == 62: store(v.get(a[0], a[0]), v[a[1]]); continue
        t, r, x = a[0], a[1], a[2:]
        if op == 61: v[r] = load(v.get(x[0], x[0]))
        elif op == 65: v[r] = place(v.get(x[0], x[0])) + tuple(v[i] for i in x[1:])
        elif op == 245: v[r] = next(v[x[i]] for i in range(0, len(x), 2) if x[i + 1] == prev)
        elif op == 81:
            y = v[x[0]]
            for i in x[1:]: y = y[i]
            v[r] = y
        elif op == 80: v[r] = [z for i in x for z in (v[i] if isinstance(v[i], list) else [v[i]])]
        elif op == 79: y = v[x[0]] + v[x[1]]; v[r] = [y[i] for i in x[2:]]
        elif op == 82: y = list(v[x[1]]); y[x[2]] = v[x[0]]; v[r] = y
        elif op in BIN: v[r] = rnd(t, each(BIN[op], v[x[0]], v[x[1]]))
        elif op == 142: v[r] = rnd(t, [i * v[x[1]] for i in v[x[0]]])
        elif op == 127: v[r] = each(lambda i: -i, v[x[0]])
        elif op == 148: s = [rnd(m.type[t][0] and t, i * j) for i, j in zip(v[x[0]], v[x[1]])]; v[r] = rnd(t, sum(s))
        elif op == 169: c, y, z = (v[i] for i in x); v[r] = [(p if q else s) for q, p, s in zip(c, y, z)] if isinstance(c, list) else y if c else z
        elif op in CMP: v[r] = each(CMP[op], v[x[0]], v[x[1]])
        elif op == 168: v[r] = each(lambda i: not i, v[x[0]])
        elif op in (154, 155): v[r] = (any if op == 154 else all)(v[x[0]])
        elif op in (115,): v[r] = rnd(t, v[x[0]])
        elif op == 113: v[r] = v[x[0]]
        elif op in (109, 110): v[r] = each(lambda i: int(i) if i == i and not math.isinf(i) else 0, v[x[0]])
        elif op in (111, 112): v[r] = rnd(t, each(float, v[x[0]]))
        elif op == 199: v[r] = each(lambda i, j: i & j, v[x[0]], v[x[1]])
        elif op in (87, 88):
            s, c, rest = v[x[0]], v[x[1]], x[2:]; how = ('implicit', 0.0)
            if rest:
                i = 1
                if rest[0] & 1: how = ('bias', v[rest[i]]); i += 1
                if rest[0] & 2: how = ('lod', v[rest[i]]); i += 1
                off = v[rest[i]] if rest[0] & 8 else None
                if rest[0] & ~11: raise Unknown('image operand')
                how += (tuple(off),) if off else ()
            v[r] = env.texture(s[1], tuple(c), how)
        elif op == 98: v[r] = env.inplace(v[x[0]][2])
        elif op == 100: v[r] = v[x[0]]
        elif op in (207, 208, 209):
            key = (r,)
            if record is not None: record[key] = v[x[0]]; v[r] = each(lambda i: 0.0, v[x[0]])
            else:
                here = v[x[0]]; dx, dy = (each(lambda i, j: j - i, here, quad[q][key]) for q in (1, 2)); v[r] = rnd(t, dx if op == 207 else dy if op == 208 else each(lambda i, j: abs(i) + abs(j), dx, dy))
        elif op == 12:
            n, y = x[1], [v[i] for i in x[2:]]
            if n == 66: v[r] = rnd(t, math.sqrt(sum(i * i for i in y[0])) if isinstance(y[0], list) else abs(y[0]))
            elif n == 69: q = math.sqrt(sum(i * i for i in y[0])); v[r] = rnd(t, [sdiv(i, q) for i in y[0]])
            elif n == 49: v[r] = rnd(t, each(lambda l, h, i: (lambda q: q * q * (3 - 2 * q))(min(max(sdiv(i - l, h - l), 0.0), 1.0)), *y))
            elif n in EXT: v[r] = rnd(t, each(EXT[n], *y))
            else: raise Unknown('extended %d' % n)
        else: raise Unknown('opcode %d' % op)
    out = {}
    for var, (t, cls) in m.var.items():
        if cls == 3 and var in mem: out[m.dec[var].get(30, 'builtin')] = mem[var] if isinstance(mem[var], list) else [mem[var]]
    return out


class Env:
    """Random but fixed: inputs linear in the pixel, uniforms of plain values, textures that are functions of (texture, coordinate, level)."""
    def __init__(self, rnd, position=None):
        self.r = rnd; self.pos = position or (rnd.randrange(4, 200) + .5, rnd.randrange(4, 200) + .5); self.dx = (0, 0)
        self.base = {}; self.grad = {}; self.bytes = {}; self.tiles = {}; self.seed = rnd.randrange(1 << 30)

    def moved(self, q):
        e = Env.__new__(Env); e.__dict__ = dict(self.__dict__); e.dx = (1, 0) if q == 1 else (0, 1); return e

    def input(self, loc, c):
        if (loc, c) not in self.base: self.base[loc, c] = f32(self.r.uniform(-.2, 1.2)); self.grad[loc, c] = [f32(self.r.uniform(-.02, .02)) for _ in range(2)]
        return f32(self.base[loc, c] + self.grad[loc, c][0] * self.dx[0] + self.grad[loc, c][1] * self.dx[1])

    def position(self, c): return self.pos[c] + self.dx[c] if c < 2 else (0.0, 1.0)[c - 2]

    def uniform(self, b, off, n):
        if b not in self.bytes:                                   # every aligned half and float reads as a plain number
            q = b''
            for i in range(64):
                x = self.r.choice([-1.5, -.5, .125, .25, .5, .75, 1.25, 2.0]) if self.r.random() < .3 else self.r.uniform(-1.5, 1.5); q += struct.pack('<f', x)
            self.bytes[b] = bytearray(q)
        return bytes(self.bytes[b][off:off + n])

    def halves(self, b, offs):
        self.uniform(b, 0, 1)
        for o in offs: self.bytes[b][o:o + 2] = struct.pack('<e', self.r.uniform(-1.5, 1.5))

    def texture(self, t, c, how):
        key = repr((self.seed, t, [round(x, 5) for x in c], [round(x, 5) if isinstance(x, float) else x for x in how]))
        h = int.from_bytes(hashlib.blake2b(key.encode(), digest_size=8).digest(), 'little'); return [(h >> (16 * i) & 255) / 255 for i in range(4)]

    def inplace(self, i):
        if i not in self.tiles: a = self.r.randrange(1, 256); self.tiles[i] = [self.r.randrange(a + 1) / 255 for _ in range(3)] + [a / 255]
        return self.tiles[i]
