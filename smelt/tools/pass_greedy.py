#!/usr/bin/env python3
"""Which feature, then which next, opens the most render passes for Smelt (INTEGRATION-NOTES.md, section 3b).

usage: pass_greedy.py RUN_DIR [--since-frame 1245] [--present]
RUN_DIR   the M0 recording (~/idroid-m0/run1; never in git).

Every pass gets the set of reasons that keep it on Vulkan:
- shader reasons: compiler refusals of every pipeline bound in it (compiler/examples/census.rs), named finer than
  census.category() (the "other" bucket is split, see fine());
- pass reasons: attachment shape not built in smelt-cmd, colour-0 size not in PASS_SIZES (ATTACH-NOTES 13),
  number of textures bound, and the host present pass (pipeline from a source library).
Greedy: repeatedly add the reason that opens most passes (ties: draws); when no single reason opens any pass, the
reason present in most still-closed passes is taken (gain 0, marked). Then the smallest pipeline sets (greedy set
cover, pass reasons assumed solved) for 1 %, 5 %, 25 % of passes, pipelines named by hash only.
Counts and hashes only on stdout. --present prints the present pass's measured state (local look only).
"""
import argparse, collections, hashlib, os, re, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE); sys.path.insert(0, os.path.join(ROOT, 'compiler', 'tools'))
import m0_census as mc  # noqa: E402
import shader_needs as SN  # noqa: E402
import census as CE  # noqa: E402

BUILT_FMT = {'BGRA8Unorm', 'RGBA16Float', 'R32Float', 'RGBA8Unorm', '?'}


def accepted_sizes():
    """Sizes smelt-cmd accepts, read from its source so reruns follow it: multi-target passes = passes.rs PASS_SIZES
    (w, h, linear); single targets = size.rs OPTIMAL_CAPTURED (optimal) and USC_LINEAR_08 keys (linear) plus PASS_SIZES."""
    src = lambda f: open(os.path.join(ROOT, 'smelt', 'smelt-cmd', 'src', f)).read()
    ps = src('passes.rs'); sz = src('size.rs')
    blk = lambda text, name: text[text.index(name):text.index(';', text.index(name))]
    multi = {(int(w), int(h), l == 'true') for w, h, l in re.findall(r'\((\d+), (\d+), (true|false)\)', blk(ps, 'pub const PASS_SIZES'))}
    single = set(multi)
    single |= {(int(w), int(h), False) for w, h in re.findall(r'\((\d+), (\d+)\)', blk(sz, 'pub const OPTIMAL_CAPTURED'))}
    single |= {(int(w), int(h), True) for w, h in re.findall(r'\(\((\d+), (\d+)\),', blk(sz, 'pub const USC_LINEAR_08'))}
    return multi, single


MULTI_SIZES, SINGLE_SIZES = accepted_sizes()


def fine(stage, x):
    """One refusal text -> a named reason; census.category() except its 'other' bucket and the texture forms."""
    t = re.sub(r'`[^`]*`', '', x)
    rules = [
        (r'extractvalue from Val', 'struct member of a call result (texture sample / intrinsic returning a struct)'),
        (r'extractvalue', 'extractvalue other'),
        (r'insertvalue', 'insertvalue into a value'),
        (r'pointer that is not a buffer', 'load/GEP through a local pointer (alloca / threadgroup)'),
        (r'struct constant Null', 'null struct constant'),
        (r'undef or not a plain value', 'output undef / not plain'),
        (r'type Array', 'local array type'),
        (r'GEP index that is not a 32-bit', 'GEP index not 32-bit'),
        (r'64-bit integer', '64-bit integers'),
        (r'air\.any|air\.all', 'any/all on bool vectors'),
        (r'fast_clamp|clamp|saturate', 'clamp / saturate'),
        (r'fma|fmuladd', 'fma / fmuladd'),
        (r'Convert .*F16|F16.*Convert', 'half <-> float conversion'),
        (r'texture form: (sample offset, D2, lod \w+( const)?)', None),
    ]
    for pat, name in rules:
        m = re.search(pat, t)
        if m:
            if name is None: return '%s: texture %s' % (stage, m.group(1))
            return '%s: %s' % (stage, name)
    m = re.search(r'call to ([\w.]+)', t)
    if m: return '%s: intrinsic %s' % (stage, re.sub(r'\.v\d+\w+$|\.[fi]\d+$', '', m.group(1)))
    return CE.category(stage, x)


class Walk(mc.Census):
    def __init__(self, since):
        super().__init__(since_frame=since)
        self.out_frames, self.cur, self.enc, self.pso_of = [], [], {}, {}
        self.libsrc, self.fnspec = {}, {}

    def call(self, sel, recv, result, args, answers):
        if sel == 'm2v.present':
            if self.in_range(): self.out_frames.append(self.cur)
            self.cur = []
        super().call(sel, recv, result, args, answers)
        if sel == 'newLibraryWithData:error:' and args and isinstance(args[0], tuple): self.libsrc[result] = args[0][1]
        elif sel.startswith('newLibraryWithSource'): self.libsrc[result] = 'source'
        elif sel.startswith('newFunctionWithName') and args and result:
            consts = []
            if len(args) > 1 and isinstance(args[1], list):
                for c in args[1]:
                    if not isinstance(c, dict): continue
                    dt = c.get('dataType'); v = c.get('value') or []; size = SN.DT_SIZE.get(dt)
                    consts.append((c.get('index'), dt, bytes(v[:size] if size else v).hex()))
            self.fnspec[result] = (self.libsrc.get(recv, '?'), args[0], tuple(sorted(consts, key=lambda x: (x[0] is None, x[0]))))
        elif sel.startswith('newRenderPipelineState') and args and isinstance(args[0], dict) and result:
            d = args[0]; cols = []
            for item in d.get('colors') or []:
                if isinstance(item, list) and len(item) == 2 and isinstance(item[1], dict):
                    c = item[1]; cols.append('c%s:%s%s' % (item[0], mc.fmt_name(c.get('pixelFormat')), '+blend' if c.get('blendingEnabled') else ''))
            self.pso_of[result] = (self.fnspec.get(mc.obj(d.get('vertex'))), self.fnspec.get(mc.obj(d.get('fragment'))), ' '.join(cols))
        elif sel == 'renderCommandEncoderWithDescriptor:' and result and args:
            d = self.pass_desc.get(mc.obj(args[0])) or {'colors': {}, 'depth': None, 'stencil': None, 'pass': {}}
            atts = []
            for i in sorted(d['colors']):
                a = d['colors'][i]; t = mc.obj(a.get('texture'))
                if t: atts.append((i, self.tex_info.get(t, ('?', None, None, '?', '?', 1)), a.get('loadAction'), a.get('storeAction')))
            ds = any(d[k] and mc.obj(d[k].get('texture')) for k in ('depth', 'stencil'))
            self.enc[result] = {'atts': atts, 'ds': ds, 'draws': 0, 'psos': set(), 'tex': set(), 'insts': 0}
        elif recv in self.enc:
            e = self.enc[recv]
            if sel == 'setRenderPipelineState:' and args: e['psos'].add(self.pso_of.get(mc.obj(args[0]), 'unresolved'))
            elif sel.startswith('draw'): e['draws'] += 1
            elif sel.startswith('setFragmentTexture') or sel.startswith('setVertexTexture'):
                if args and mc.obj(args[0]): e['tex'].add(mc.obj(args[0]))
            elif sel == 'endEncoding':
                if self.in_range(): self.cur.append(e)
                del self.enc[recv]


def pass_reasons(e):
    r = set()
    fm = [a[1][0] for a in e['atts']]
    if e['ds']: r.add('pass: depth/stencil attachment')
    for f in fm:
        if f not in BUILT_FMT: r.add('pass: attachment format %s' % f)
    if any((a[1][5] or 1) != 1 for a in e['atts']): r.add('pass: MSAA')
    nstored16 = sum(1 for a in e['atts'] if a[1][0] == 'RGBA16Float')
    if nstored16 >= 3: r.add('pass: three RGBA16F targets')
    if e['atts']:
        w, h = e['atts'][0][1][1], e['atts'][0][1][2]
        lin = e['atts'][0][1][4] == 'shared'  # [guess] shared = linear; private/memoryless = optimal
        ok = SINGLE_SIZES if len(e['atts']) == 1 else MULTI_SIZES
        if w is None: r.add('pass: colour 0 not created in stream (drawable), size unknown')
        elif (w, h, lin) not in ok: r.add('pass: colour-0 size not accepted by smelt-cmd')
    n = len(e['tex'])
    if n == 1: r.add('pass: 1 texture bound')
    elif n >= 2: r.add('pass: 2+ textures bound')
    return r


def main():
    ap = argparse.ArgumentParser(); ap.add_argument('run_dir'); ap.add_argument('--since-frame', type=int, default=1245)
    ap.add_argument('--present', action='store_true'); a = ap.parse_args()
    W = Walk(a.since_frame)
    for stem, files in sorted(mc.segments_of(os.path.join(a.run_dir, 'm0')).items()):
        sub = Walk(a.since_frame); sub.feed(files); sub.out_frames.append(sub.cur) if sub.cur and sub.in_range() else None
        W.out_frames += sub.out_frames
    frames = W.out_frames
    cache = {}

    vfmt = CE.vertex_formats(a.run_dir) if hasattr(CE, 'vertex_formats') else {}

    def refusals(spec, stage, fm=''):
        if not spec or spec[0] in ('?', 'source'): return ['pass: host present pass (source library)'] if spec and spec[0] == 'source' else ['%s: no library blob' % stage]
        if (spec, fm) not in cache:
            blob = os.path.join(a.run_dir, 'blobs', spec[0])
            cargs = ['%d:%d:%s' % c for c in spec[2] if c[0] is not None and c[1] is not None]
            out = subprocess.run([CE.BIN, blob, spec[1]] + cargs, capture_output=True, text=True, timeout=600, stdin=subprocess.DEVNULL,
                                 env=dict(os.environ, CENSUS_VFMT=fm)).stdout.strip()
            cache[(spec, fm)] = set() if out.startswith('ACCEPT') else {fine(stage, x) for x in (out.split(' ', 2) + ['', ''])[2].split(' ;; ') if x.strip()}
        return cache[(spec, fm)]

    pid = lambda k: hashlib.sha256(repr(k).encode()).hexdigest()[:10]
    preason = {}
    for f in frames:
        for e in f:
            for k in e['psos']:
                if k not in preason:
                    preason[k] = {'unresolved pipeline'} if k == 'unresolved' else set(refusals(k[0], 'vertex', vfmt.get(k, ''))) | set(refusals(k[1], 'fragment'))
    P = []  # (frame index, draws, reasons, pipeline set)
    for fi, f in enumerate(frames):
        for e in f:
            rs = set(pass_reasons(e))
            for k in e['psos']: rs |= preason[k]
            P.append((fi, e['draws'], frozenset(rs), frozenset(e['psos'])))
    tp, td, tf = len(P), sum(p[1] for p in P), len(frames)
    print('frames %d, passes %d, draws %d, pipelines %d\n' % (tf, tp, td, len(preason)))

    # 1. the split of the old "other" category, and every reason
    allr = collections.Counter(); rp = collections.Counter(); rb = collections.Counter()
    for p in P:
        for r in p[2]: allr[r] += 1
    for k, rs in preason.items():
        for r in rs: rp[r] += 1
    binds = collections.Counter()
    for k, n in SN.walk(a.run_dir, a.since_frame)[0].items():
        for r in preason.get(k, ()): rb[r] += n
        binds[k] = n
    tb = sum(binds.values())
    print('| reason | pipelines | binds | % binds | passes blocked | % passes |'); print('|---|---|---|---|---|---|')
    for r, n in allr.most_common():
        print('| %s | %s | %s | %s | %d | %.1f |' % (r, rp[r] or '-', rb[r] or '-', ('%.1f' % (100.0 * rb[r] / tb)) if rb[r] else '-', n, 100.0 * n / tp))

    # 2. greedy order
    print('\n| step | feature added | passes open | % | draws | % | frames all open | % |'); print('|---|---|---|---|---|---|---|---|')
    done = set(); fopen = lambda: sum(1 for fi in range(tf) if all(p[2] <= done for p in P if p[0] == fi))
    step = 0
    while True:
        closed = [p for p in P if not p[2] <= done]
        if not closed: break
        cand = {r for p in closed for r in p[2]} - done
        opens = lambda add: sum(1 for p in closed if p[2] - done <= add)
        best = max(cand, key=lambda r: (opens({r}), sum(p[1] for p in closed if p[2] - done <= {r}), r))
        if opens({best}):
            picked = [best]
        else:  # no single feature opens a pass: best pair among the 15 most blocking
            top = sorted(cand, key=lambda r: (-sum(1 for p in closed if r in p[2]), r))[:15]
            pr = max(((x, y) for i, x in enumerate(top) for y in top[i + 1:]), key=lambda xy: (opens(set(xy)), sorted(xy)))
            picked = list(pr) if opens(set(pr)) else [top[0]]
        gain = opens(set(picked)); done.update(picked); step += 1; best = ' + '.join(picked)
        op = [p for p in P if p[2] <= done]
        print('| %d | %s%s | %d | %.1f | %d | %.1f | %d | %.1f |' % (step, best, '' if gain else ' (opens nothing alone: most blocking)', len(op), 100.0 * len(op) / tp,
              sum(p[1] for p in op), 100.0 * sum(p[1] for p in op) / max(td, 1), fopen(), 100.0 * fopen() / max(tf, 1)))
        if step >= 25 and len(op) * 4 >= tp * 3: break

        if step == 6 or best.startswith('pass: host present'):
            full = [fi for fi in range(tf) if all(p[2] <= done for p in P if p[0] == fi)]
            only = sum(1 for fi in full if all(any(k != 'unresolved' and k[0] and k[0][0] == 'source' for k in p[3]) for p in P if p[0] == fi))
            npass = collections.Counter(sum(1 for p in P if p[0] == fi) for fi in full)
            print('|  | (full frames now %d: %d hold nothing but the present pass; passes per full frame %s) |  |  |  |  |  |  |'
                  % (len(full), only, dict(sorted(npass.items()))))

    # 3. smallest pipeline sets (pass reasons assumed solved)
    print('\nSmallest pipeline sets (greedy cover, pass-level reasons assumed solved; "host present" pipelines included):\n')
    groups = collections.Counter(p[3] for p in P)
    have, opened = set(), 0
    for goal in (0.01, 0.05, 0.25):
        while opened < goal * tp:
            g = max((g for g in groups if not g <= have), key=lambda g: (sum(n for h, n in groups.items() if not h <= have and h <= have | g) / max(len(g - have), 1)))
            have |= g; opened = sum(n for h, n in groups.items() if h <= have)
        print('- %d %% of passes: %d pipelines open %d passes: %s' % (goal * 100, len(have), opened, ' '.join(sorted(pid(k) for k in have))))
        for k in sorted(have, key=pid): print('  - %s: %s' % (pid(k), '; '.join(sorted(preason[k])) or 'accepted'))

    if a.present:
        pr = [e for f in frames for e in f if any(k != 'unresolved' and k[0] and k[0][0] == 'source' for k in e['psos'])]
        c = collections.Counter((tuple((x[0], x[1][0], x[1][1], x[1][2], x[1][4], x[2], x[3]) for x in e['atts']), e['draws'], len(e['tex'])) for e in pr)
        print('\npresent passes %d' % len(pr))
        for k, n in c.most_common(10): print(n, k)
        for k in {k for e in pr for k in e['psos']}: print('pso', k[0][1] if k[0] else None, k[1][1] if k[1] else None, k[2], sorted(preason[k]))


if __name__ == '__main__':
    main()
